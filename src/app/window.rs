use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use global_hotkey::GlobalHotKeyEvent;
use muda::MenuEvent;
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::{Fullscreen, WindowBuilder};
use tokio::sync::mpsc;
use tracing::{error, info, warn};
use tray_icon::menu::MenuEvent as TrayMenuEvent;
use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};
use url::Url;
use wry::{NewWindowResponse, WebContext, WebViewBuilder};

use crate::app::autostart;
use crate::app::icon;
use crate::app::menu::{AppMenuBar, MenuAction};
use crate::app::single_instance::{self, InstanceAcquisition};
use crate::app::tray::{AppTray, TrayAction};
use crate::cli::CliArgs;
use crate::config::ConfigStore;
use crate::frontend;
use crate::i18n::Language;
use crate::ipc::{FrontendMessage, PlayerControlCommand};
use crate::plugins::proxy::{self, AuthProxyConfig};
use crate::plugins::shortcuts::{GlobalShortcutsBridge, OsMediaControls, ShortcutsConfig};
use crate::plugins::{BackendNotification, PluginRuntimeManager};
use crate::song_info::SharedPlayerState;

#[derive(Debug)]
pub enum UserEvent {
    IpcRaw(String),
    Control(PlayerControlCommand),
    BackendNotify(BackendNotification),
    Menu(muda::MenuId),
    TrayMenu(tray_icon::menu::MenuId),
    TrayClick,
    HotKey(GlobalHotKeyEvent),
    ExternalWake(Option<String>),
    SmokeRunCheck,
    SmokeTimeout,
}

const ALLOWED_IN_APP_HOSTS: &[&str] = &[
    "music.youtube.com",
    "accounts.google.com",
    "accounts.youtube.com",
    "consent.youtube.com",
    "consent.google.com",
    "myaccount.google.com",
    "gds.google.com",
    "www.youtube.com",
    "youtube.com",
];

pub fn is_safe_external_url(raw_url: &str) -> bool {
    Url::parse(raw_url).is_ok_and(|u| matches!(u.scheme(), "https" | "http"))
}

pub fn is_allowed_in_app_url(raw_url: &str, allow_local_and_about: bool) -> bool {
    if raw_url.starts_with("blob:") {
        return true;
    }
    if allow_local_and_about
        && (raw_url.starts_with("about:") || raw_url.starts_with("data:"))
    {
        return true;
    }
    let Ok(parsed) = Url::parse(raw_url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let lower = host.to_ascii_lowercase();
    if allow_local_and_about
        && matches!(parsed.scheme(), "http" | "https")
        && (lower == "127.0.0.1" || lower == "localhost")
    {
        return true;
    }
    if parsed.scheme() != "https" {
        return false;
    }
    ALLOWED_IN_APP_HOSTS
        .iter()
        .any(|h| lower == *h || lower.ends_with(&format!(".{h}")))
}

pub fn is_ytm_url(raw_url: &str) -> bool {
    Url::parse(raw_url).is_ok_and(|u| {
        u.scheme() == "https"
            && u.host_str()
                .is_some_and(|h| h.eq_ignore_ascii_case("music.youtube.com"))
    })
}

fn is_allowed_ipc_origin(uri: &str, allow_local_and_about: bool) -> bool {
    if is_ytm_url(uri) {
        return true;
    }
    if allow_local_and_about {
        if uri.starts_with("about:") {
            return true;
        }
        if let Ok(parsed) = Url::parse(uri)
            && matches!(parsed.scheme(), "http" | "https")
            && parsed
                .host_str()
                .is_some_and(|h| h == "127.0.0.1" || h.eq_ignore_ascii_case("localhost"))
        {
            return true;
        }
    }
    false
}

fn position_visible_on_monitors(
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    event_loop: &tao::event_loop::EventLoopWindowTarget<UserEvent>,
) -> bool {
    let win_right = x.saturating_add(width as i32);
    let win_bottom = y.saturating_add(height as i32);
    event_loop.available_monitors().any(|m| {
        let scale = m.scale_factor();
        let pos = m.position().to_logical::<i32>(scale);
        let size = m.size().to_logical::<i32>(scale);
        let mon_right = pos.x.saturating_add(size.width);
        let mon_bottom = pos.y.saturating_add(size.height);
        let overlap_w = win_right.min(mon_right) - x.max(pos.x);
        let overlap_h = win_bottom.min(mon_bottom) - y.max(pos.y);
        overlap_w >= 80 && overlap_h >= 60
    })
}

#[cfg(windows)]
fn apply_windows_dark_titlebar(window: &tao::window::Window) {
    use tao::platform::windows::WindowExtWindows;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};

    let hwnd = HWND(window.hwnd() as *mut std::ffi::c_void);
    let enabled: i32 = 1;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &enabled as *const i32 as *const std::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
    }
}

#[cfg(windows)]
fn raw_hwnd(window: &tao::window::Window) -> Option<*mut std::ffi::c_void> {
    use tao::platform::windows::WindowExtWindows;
    Some(window.hwnd() as *mut std::ffi::c_void)
}

#[cfg(not(windows))]
fn raw_hwnd(_window: &tao::window::Window) -> Option<*mut std::ffi::c_void> {
    None
}

pub fn run(args: CliArgs) -> i32 {
    let config_store = match &args.config_dir {
        Some(dir) => ConfigStore::load_from_dir(dir),
        None => ConfigStore::load_default(),
    };
    let cfg = config_store.get();
    let startup_url = cfg.effective_startup_url(args.url.as_deref());

    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            error!("Failed to initialize tokio runtime: {}", e);
            return 1;
        }
    };
    let _rt_guard = rt.enter();

    let player = SharedPlayerState::new();
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<PlayerControlCommand>();
    let (notify_tx, mut notify_rx) = mpsc::unbounded_channel::<BackendNotification>();

    let allow_local_and_about = args.smoke_test || args.url.is_some();
    let plugin_mgr = PluginRuntimeManager::new(
        config_store.clone(),
        player.clone(),
        cmd_tx.clone(),
        notify_tx,
        args.smoke_test,
        args.api_only,
    );
    plugin_mgr.start();

    if args.api_only {
        info!("Running in --api-only headless mode");
        tokio::spawn(async move {
            while cmd_rx.recv().await.is_some() {}
        });
        tokio::spawn(async move {
            while notify_rx.recv().await.is_some() {}
        });
        rt.block_on(async {
            let _ = tokio::signal::ctrl_c().await;
        });
        return 0;
    }

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy: EventLoopProxy<UserEvent> = event_loop.create_proxy();

    // Single instance guard (skip in smoke-test only if lock isn't needed, or isolate by config_dir)
    let mut instance_guard = if !args.smoke_test {
        let wake_proxy = proxy.clone();
        match single_instance::acquire_or_forward(
            config_store.config_dir(),
            args.url.as_deref(),
            move |url| {
                let _ = wake_proxy.send_event(UserEvent::ExternalWake(url));
            },
        ) {
            InstanceAcquisition::Primary(guard) => Some(guard),
            InstanceAcquisition::SecondaryForwarded => {
                info!("Forwarded launch to existing Pear Desktop instance");
                return 0;
            }
        }
    } else {
        None
    };

    // Bridge tokio channels -> tao EventLoopProxy
    {
        let p = proxy.clone();
        tokio::spawn(async move {
            while let Some(cmd) = cmd_rx.recv().await {
                if p.send_event(UserEvent::Control(cmd)).is_err() {
                    break;
                }
            }
        });
    }
    {
        let p = proxy.clone();
        tokio::spawn(async move {
            while let Some(n) = notify_rx.recv().await {
                if p.send_event(UserEvent::BackendNotify(n)).is_err() {
                    break;
                }
            }
        });
    }

    // Bridge muda, tray-icon, global-hotkey -> tao EventLoopProxy
    {
        let p = proxy.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |ev: MenuEvent| {
            let _ = p.send_event(UserEvent::Menu(ev.id));
        })));
    }
    {
        let p = proxy.clone();
        TrayMenuEvent::set_event_handler(Some(Arc::new(move |ev: TrayMenuEvent| {
            let _ = p.send_event(UserEvent::TrayMenu(ev.id));
        })));
    }
    {
        let p = proxy.clone();
        TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = ev
            {
                let _ = p.send_event(UserEvent::TrayClick);
            }
        }));
    }
    {
        let p = proxy.clone();
        GlobalHotKeyEvent::set_event_handler(Some(move |ev: GlobalHotKeyEvent| {
            let _ = p.send_event(UserEvent::HotKey(ev));
        }));
    }

    let window_title = cfg
        .options
        .custom_window_title
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Pear Desktop".to_string());

    let init_width = cfg.window_size.width.max(480);
    let init_height = cfg.window_size.height.max(360);
    let mut win_builder = WindowBuilder::new()
        .with_title(window_title)
        .with_inner_size(LogicalSize::new(init_width, init_height))
        .with_always_on_top(cfg.options.always_on_top)
        .with_visible(!args.smoke_test && (cfg.options.app_visible || !cfg.options.tray));

    let has_saved_pos = !(cfg.window_position.x == -1 && cfg.window_position.y == -1);
    if has_saved_pos
        && position_visible_on_monitors(
            cfg.window_position.x,
            cfg.window_position.y,
            init_width,
            init_height,
            &event_loop,
        )
    {
        win_builder = win_builder.with_position(LogicalPosition::new(
            cfg.window_position.x,
            cfg.window_position.y,
        ));
    }
    if cfg.window_maximized {
        win_builder = win_builder.with_maximized(true);
    }
    if let Some(ico) = icon::tao_icon() {
        win_builder = win_builder.with_window_icon(Some(ico));
    }

    let window = match win_builder.build(&event_loop) {
        Ok(w) => w,
        Err(e) => {
            error!("Failed to build window: {}", e);
            return 1;
        }
    };

    #[cfg(windows)]
    apply_windows_dark_titlebar(&window);

    let menu_bar = AppMenuBar::build(&cfg);
    if !args.smoke_test {
        menu_bar.attach_to_window(&window);
        if cfg.options.hide_menu {
            menu_bar.set_visible(&window, false);
        }
    }

    let lang = Language::from_opt(cfg.options.language.as_deref());
    let mut tray: Option<AppTray> = if !args.smoke_test && cfg.options.tray {
        AppTray::create(lang)
    } else {
        None
    };
    if !args.smoke_test && tray.is_none() && !window.is_visible() {
        window.set_visible(true);
    }

    let mut shortcuts_bridge = GlobalShortcutsBridge::new();
    let shortcuts_cfg: ShortcutsConfig = cfg.plugin_config("shortcuts");
    if !args.smoke_test {
        shortcuts_bridge.apply_config(&shortcuts_cfg);
    }

    let mut media_controls = if !args.smoke_test && cfg.is_plugin_enabled("taskbar-mediacontrol") {
        Some(OsMediaControls::new(raw_hwnd(&window), cmd_tx.clone()))
    } else {
        None
    };

    // WebView2 setup
    let themes = config_store.load_theme_css();
    let init_script = frontend::build_initialization_script(&cfg, &themes);

    let mut web_context = WebContext::new(Some(config_store.webview_data_dir()));
    let mut wv_builder = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_url(&startup_url)
        .with_devtools(args.devtools)
        .with_autoplay(true)
        .with_initialization_script(&init_script);

    if cfg.options.override_user_agent {
        wv_builder = wv_builder.with_user_agent(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        );
    }

    let proxy_raw = if cfg.is_plugin_enabled("auth-proxy-adapter") {
        let p: AuthProxyConfig = cfg.plugin_config("auth-proxy-adapter");
        if !p.proxy.is_empty() {
            Some(p.proxy)
        } else {
            Some(cfg.options.proxy.clone())
        }
    } else if !cfg.options.proxy.is_empty() {
        Some(cfg.options.proxy.clone())
    } else {
        None
    };
    let parsed_proxy = proxy_raw.as_deref().and_then(proxy::parse_wry_proxy);
    if let Some(wry_proxy) = parsed_proxy.clone() {
        wv_builder = wv_builder.with_proxy_config(wry_proxy);
    }

    #[cfg(windows)]
    {
        use wry::{ProxyConfig, WebViewBuilderExtWindows};
        let mut browser_args = String::from(
            "--autoplay-policy=no-user-gesture-required --disable-features=HardwareMediaKeyHandling,msWebOOUI,msPdfOOUI,msSmartScreenProtection",
        );
        if cfg.options.disable_hardware_acceleration {
            browser_args.push_str(" --disable-gpu");
        }
        if let Some(wry_proxy) = &parsed_proxy {
            match wry_proxy {
                ProxyConfig::Http(ep) => {
                    browser_args.push_str(&format!(" --proxy-server=http://{}:{}", ep.host, ep.port));
                }
                ProxyConfig::Socks5(ep) => {
                    browser_args.push_str(&format!(" --proxy-server=socks5://{}:{}", ep.host, ep.port));
                }
            }
        }
        wv_builder = wv_builder.with_additional_browser_args(browser_args);
    }

    let ipc_proxy = proxy.clone();
    wv_builder = wv_builder.with_ipc_handler(move |req| {
        let uri_str = req.uri().to_string();
        if is_allowed_ipc_origin(&uri_str, allow_local_and_about) {
            let _ = ipc_proxy.send_event(UserEvent::IpcRaw(req.body().clone()));
        } else {
            warn!("Blocked IPC message from untrusted origin: {}", uri_str);
        }
    });

    wv_builder = wv_builder.with_navigation_handler(move |nav_url| {
        if is_allowed_in_app_url(&nav_url, allow_local_and_about) {
            true
        } else {
            if is_safe_external_url(&nav_url) {
                let _ = open::that(&nav_url);
            }
            false
        }
    });

    let nw_proxy = proxy.clone();
    wv_builder = wv_builder.with_new_window_req_handler(move |nav_url, _features| {
        if is_ytm_url(&nav_url) {
            let _ = nw_proxy.send_event(UserEvent::Control(PlayerControlCommand::Navigate(nav_url)));
            NewWindowResponse::Deny
        } else if is_allowed_in_app_url(&nav_url, false) {
            NewWindowResponse::Allow
        } else {
            if is_safe_external_url(&nav_url) {
                let _ = open::that(&nav_url);
            }
            NewWindowResponse::Deny
        }
    });

    let webview = match wv_builder.build(&window) {
        Ok(wv) => wv,
        Err(e) => {
            error!("Failed to build WebView2: {}", e);
            return 1;
        }
    };

    if args.devtools {
        webview.open_devtools();
    }

    if args.smoke_test {
        let p = proxy.clone();
        let timeout = args.smoke_timeout_secs;
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(timeout)).await;
            let _ = p.send_event(UserEvent::SmokeTimeout);
        });
    }

    let mut api_bound_addr: Option<SocketAddr> = None;
    let mut smoke_triggered = false;
    let mut last_geometry_save = std::time::Instant::now() - Duration::from_secs(5);
    let mut geometry_dirty = false;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::WindowEvent { event, .. } => match event {
                WindowEvent::CloseRequested => {
                    let cur_cfg = config_store.get();
                    if cur_cfg.options.tray && tray.is_some() && !args.smoke_test {
                        window.set_visible(false);
                    } else {
                        save_window_geometry(&window, &config_store);
                        drop(instance_guard.take());
                        *control_flow = ControlFlow::Exit;
                    }
                }
                WindowEvent::Resized(_) | WindowEvent::Moved(_) if !args.smoke_test => {
                    geometry_dirty = true;
                    if last_geometry_save.elapsed() >= Duration::from_millis(500) {
                        save_window_geometry(&window, &config_store);
                        last_geometry_save = std::time::Instant::now();
                        geometry_dirty = false;
                    }
                }
                _ => {}
            },

            Event::UserEvent(user_ev) => match user_ev {
                UserEvent::IpcRaw(raw) => match serde_json::from_str::<FrontendMessage>(&raw) {
                    Ok(msg) => {
                        handle_frontend_message(
                            msg,
                            &window,
                            &webview,
                            &config_store,
                            &player,
                            &plugin_mgr,
                            &menu_bar,
                            &mut tray,
                            &mut shortcuts_bridge,
                            &mut media_controls,
                            &cmd_tx,
                            &proxy,
                            args.smoke_test,
                            &mut smoke_triggered,
                            api_bound_addr,
                            control_flow,
                        );
                    }
                    Err(e) => warn!("Malformed IPC message: {} ({})", e, raw),
                },

                UserEvent::Control(cmd) => {
                    handle_control_cmd(cmd, &window, &webview, &config_store);
                }

                UserEvent::BackendNotify(notif) => match notif {
                    BackendNotification::SponsorBlockSegments { video_id, segments } => {
                        let vid_js = serde_json::to_string(&video_id).unwrap_or_else(|_| "\"\"".into());
                        let seg_js = serde_json::to_string(&segments).unwrap_or_else(|_| "[]".into());
                        let js = format!(
                            "if (window.__PEAR_CONTROL__) window.__PEAR_CONTROL__.onSponsorBlockSegments({vid_js}, {seg_js});"
                        );
                        let _ = webview.evaluate_script(&js);
                    }
                    BackendNotification::LyricsLoaded(res) => {
                        let res_js = serde_json::to_string(&res).unwrap_or_else(|_| "null".into());
                        let js = format!(
                            "if (window.__PEAR_CONTROL__) window.__PEAR_CONTROL__.onLyricsResult({res_js});"
                        );
                        let _ = webview.evaluate_script(&js);
                    }
                    BackendNotification::DownloadFinished { ok, message } => {
                        let msg_js = serde_json::to_string(&message).unwrap_or_else(|_| "\"\"".into());
                        let js = format!(
                            "if (window.__PEAR_CONTROL__) window.__PEAR_CONTROL__.onDownloadFinished({ok}, {msg_js});"
                        );
                        let _ = webview.evaluate_script(&js);
                    }
                    BackendNotification::ApiServerBound(addr) => {
                        api_bound_addr = addr;
                    }
                },

                UserEvent::Menu(menu_id) => {
                    if let Some(action) = menu_bar.actions.get(&menu_id).cloned() {
                        if matches!(action, MenuAction::Quit) {
                            save_window_geometry(&window, &config_store);
                            drop(instance_guard.take());
                            *control_flow = ControlFlow::Exit;
                        } else {
                            handle_menu_action(
                                action,
                                &window,
                                &webview,
                                &config_store,
                                &plugin_mgr,
                                &menu_bar,
                                &mut tray,
                                &mut shortcuts_bridge,
                                &mut media_controls,
                                &cmd_tx,
                            );
                        }
                    }
                }

                UserEvent::TrayMenu(menu_id) => {
                    if let Some(t) = tray.as_ref()
                        && let Some(&action) = t.actions.get(&menu_id)
                    {
                        match action {
                            TrayAction::PlayPause => {
                                handle_control_cmd(
                                    PlayerControlCommand::TogglePlay,
                                    &window,
                                    &webview,
                                    &config_store,
                                );
                            }
                            TrayAction::Previous => {
                                handle_control_cmd(
                                    PlayerControlCommand::Previous,
                                    &window,
                                    &webview,
                                    &config_store,
                                );
                            }
                            TrayAction::Next => {
                                handle_control_cmd(
                                    PlayerControlCommand::Next,
                                    &window,
                                    &webview,
                                    &config_store,
                                );
                            }
                            TrayAction::ShowHide => {
                                let vis = window.is_visible();
                                window.set_visible(!vis);
                                if !vis {
                                    window.set_focus();
                                }
                            }
                            TrayAction::Settings => {
                                window.set_visible(true);
                                window.set_focus();
                                handle_control_cmd(
                                    PlayerControlCommand::OpenSettings,
                                    &window,
                                    &webview,
                                    &config_store,
                                );
                            }
                            TrayAction::Quit => {
                                save_window_geometry(&window, &config_store);
                                drop(instance_guard.take());
                                *control_flow = ControlFlow::Exit;
                            }
                        }
                    }
                }

                UserEvent::TrayClick => {
                    let cur_cfg = config_store.get();
                    if cur_cfg.options.tray_click_play_pause {
                        handle_control_cmd(
                            PlayerControlCommand::TogglePlay,
                            &window,
                            &webview,
                            &config_store,
                        );
                    } else {
                        let vis = window.is_visible();
                        window.set_visible(!vis);
                        if !vis {
                            window.set_focus();
                        }
                    }
                }

                UserEvent::HotKey(hk_ev) => {
                    if let Some(cmd) = shortcuts_bridge.command_for_event(&hk_ev) {
                        handle_control_cmd(cmd, &window, &webview, &config_store);
                    }
                }

                UserEvent::ExternalWake(url_opt) => {
                    window.set_visible(true);
                    window.set_focus();
                    if let Some(raw_url) = url_opt {
                        let normalized = crate::config::normalize_ytm_url(&raw_url);
                        if is_ytm_url(&normalized) {
                            handle_control_cmd(
                                PlayerControlCommand::Navigate(normalized),
                                &window,
                                &webview,
                                &config_store,
                            );
                        }
                    }
                }

                UserEvent::SmokeRunCheck => {
                    if let Some(js) = PlayerControlCommand::RunSmokeCheck.to_js() {
                        let _ = webview.evaluate_script(&js);
                    }
                }

                UserEvent::SmokeTimeout => {
                    eprintln!("SMOKE_TEST_FAIL: timed out after {}s", args.smoke_timeout_secs);
                    std::process::exit(1);
                }
            },

            Event::MainEventsCleared
                if geometry_dirty && last_geometry_save.elapsed() >= Duration::from_millis(500) =>
            {
                save_window_geometry(&window, &config_store);
                last_geometry_save = std::time::Instant::now();
                geometry_dirty = false;
            }

            _ => {}
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn handle_frontend_message(
    msg: FrontendMessage,
    window: &tao::window::Window,
    webview: &wry::WebView,
    config_store: &ConfigStore,
    player: &SharedPlayerState,
    plugin_mgr: &Arc<PluginRuntimeManager>,
    menu_bar: &AppMenuBar,
    tray: &mut Option<AppTray>,
    shortcuts_bridge: &mut GlobalShortcutsBridge,
    media_controls: &mut Option<OsMediaControls>,
    cmd_tx: &mpsc::UnboundedSender<PlayerControlCommand>,
    proxy: &EventLoopProxy<UserEvent>,
    smoke_test: bool,
    smoke_triggered: &mut bool,
    api_bound_addr: Option<SocketAddr>,
    control_flow: &mut ControlFlow,
) {
    match msg {
        FrontendMessage::BridgeReady { url, plugins_loaded } => {
            info!("Frontend bridge ready at {} ({} plugins)", url, plugins_loaded);
            if !smoke_test && is_ytm_url(&url) {
                config_store.update(|c| c.url = url.clone());
            }
            if smoke_test && !*smoke_triggered {
                *smoke_triggered = true;
                let p = proxy.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(450)).await;
                    let _ = p.send_event(UserEvent::SmokeRunCheck);
                });
            }
        }
        FrontendMessage::UrlChanged { url } => {
            if !smoke_test && is_ytm_url(&url) {
                config_store.update(|c| {
                    if c.options.resume_on_start {
                        c.url = url;
                    }
                });
            }
        }
        FrontendMessage::SongInfoUpdate { mut song } => {
            song.title = crate::song_info::cleanup_name(&song.title);
            song.artist = crate::song_info::cleanup_name(&song.artist);
            if let Some(mc) = media_controls.as_mut() {
                mc.update_song(&song);
            }
            let title_base = config_store
                .get()
                .options
                .custom_window_title
                .unwrap_or_else(|| "Pear Desktop".to_string());
            if !song.title.is_empty() {
                window.set_title(&format!("{} — {}", song.title, title_base));
            }
            let p = player.clone();
            tokio::spawn(async move {
                p.update_song(song).await;
            });
        }
        FrontendMessage::TimeUpdate { elapsed } => {
            let p = player.clone();
            tokio::spawn(async move {
                p.update_position(elapsed).await;
            });
        }
        FrontendMessage::PlaybackStateUpdate { is_playing, elapsed } => {
            if let Some(mc) = media_controls.as_mut() {
                mc.update_playback(is_playing, elapsed.unwrap_or(0.0));
            }
            let p = player.clone();
            tokio::spawn(async move {
                p.update_playback(is_playing, elapsed).await;
            });
        }
        FrontendMessage::VolumeUpdate { volume } => {
            let p = player.clone();
            tokio::spawn(async move {
                p.update_volume(volume).await;
            });
        }
        FrontendMessage::QueueUpdate { items } => {
            let p = player.clone();
            tokio::spawn(async move {
                p.update_queue(items).await;
            });
        }
        FrontendMessage::LikeStateUpdate { state } => {
            let p = player.clone();
            tokio::spawn(async move {
                p.update_like_state(state).await;
            });
        }
        FrontendMessage::RepeatModeUpdate { mode } => {
            let p = player.clone();
            tokio::spawn(async move {
                p.update_repeat(mode).await;
            });
        }
        FrontendMessage::ShuffleUpdate { shuffle } => {
            let p = player.clone();
            tokio::spawn(async move {
                p.update_shuffle(shuffle).await;
            });
        }
        FrontendMessage::RequestInitState => {
            sync_frontend_config(webview, config_store);
        }
        FrontendMessage::SetAppOption { key, value } => {
            if config_store.set_option_value(&key, &value) {
                apply_runtime_options(
                    &key,
                    window,
                    webview,
                    config_store,
                    menu_bar,
                    tray,
                );
            }
        }
        FrontendMessage::SetPluginEnabled { plugin_id, enabled } => {
            config_store.update(|c| c.set_plugin_enabled(&plugin_id, enabled));
            on_plugin_config_changed(
                &plugin_id,
                window,
                webview,
                config_store,
                plugin_mgr,
                menu_bar,
                shortcuts_bridge,
                media_controls,
                cmd_tx,
            );
        }
        FrontendMessage::UpdatePluginConfig { plugin_id, patch } => {
            config_store.update(|c| c.merge_plugin_patch(&plugin_id, &patch));
            on_plugin_config_changed(
                &plugin_id,
                window,
                webview,
                config_store,
                plugin_mgr,
                menu_bar,
                shortcuts_bridge,
                media_controls,
                cmd_tx,
            );
        }
        FrontendMessage::AddThemeFile => {
            pick_and_add_theme(webview, config_store);
        }
        FrontendMessage::RemoveThemeFile { path } => {
            config_store.update(|c| c.options.themes.retain(|t| t != &path));
            sync_frontend_config(webview, config_store);
        }
        FrontendMessage::OpenExternal { url } => {
            if is_safe_external_url(&url) {
                let _ = open::that(&url);
            } else {
                warn!("Blocked unsafe OpenExternal URL: {}", url);
            }
        }
        FrontendMessage::SponsorBlockLookup { video_id } => {
            let mgr = Arc::clone(plugin_mgr);
            tokio::spawn(async move {
                mgr.lookup_sponsorblock(video_id).await;
            });
        }
        FrontendMessage::LyricsLookup {
            title,
            artist,
            album,
            duration,
            video_id,
        } => {
            let mgr = Arc::clone(plugin_mgr);
            tokio::spawn(async move {
                mgr.lookup_lyrics(video_id, title, artist, album, duration)
                    .await;
            });
        }
        FrontendMessage::DownloadSong {
            video_id,
            title,
            artist,
        } => {
            let mgr = Arc::clone(plugin_mgr);
            tokio::spawn(async move {
                mgr.download_song(video_id, title, artist).await;
            });
        }
        FrontendMessage::SmokeTestReport { passed, details } => {
            let report = serde_json::json!({
                "passed": passed,
                "apiServerAddr": api_bound_addr.map(|a| a.to_string()),
                "details": details,
            });
            let report_path = config_store.config_dir().join("smoke-report.json");
            if let Ok(pretty) = serde_json::to_string_pretty(&report) {
                let _ = std::fs::write(&report_path, pretty);
            }
            println!("SMOKE_TEST_REPORT={}", report);
            if passed {
                *control_flow = ControlFlow::Exit;
            } else {
                std::process::exit(1);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn on_plugin_config_changed(
    plugin_id: &str,
    window: &tao::window::Window,
    webview: &wry::WebView,
    config_store: &ConfigStore,
    plugin_mgr: &Arc<PluginRuntimeManager>,
    menu_bar: &AppMenuBar,
    shortcuts_bridge: &mut GlobalShortcutsBridge,
    media_controls: &mut Option<OsMediaControls>,
    cmd_tx: &mpsc::UnboundedSender<PlayerControlCommand>,
) {
    let cfg = config_store.get();
    menu_bar.sync_checks(&cfg);
    sync_frontend_config(webview, config_store);

    if plugin_id == "api-server" {
        let mgr = Arc::clone(plugin_mgr);
        tokio::spawn(async move {
            mgr.reconcile_api_server().await;
        });
    } else if plugin_id == "shortcuts" {
        let sc: ShortcutsConfig = cfg.plugin_config("shortcuts");
        shortcuts_bridge.apply_config(&sc);
    } else if plugin_id == "taskbar-mediacontrol" {
        if cfg.is_plugin_enabled("taskbar-mediacontrol") {
            if media_controls.is_none() {
                *media_controls = Some(OsMediaControls::new(raw_hwnd(window), cmd_tx.clone()));
            }
        } else if let Some(mut mc) = media_controls.take() {
            mc.detach();
        }
    }
}

fn apply_runtime_options(
    key: &str,
    window: &tao::window::Window,
    webview: &wry::WebView,
    config_store: &ConfigStore,
    menu_bar: &AppMenuBar,
    tray: &mut Option<AppTray>,
) {
    let cfg = config_store.get();
    menu_bar.sync_checks(&cfg);

    match key {
        "alwaysOnTop" => window.set_always_on_top(cfg.options.always_on_top),
        "startAtLogin" => autostart::set_start_at_login(cfg.options.start_at_login),
        "hideMenu" => menu_bar.set_visible(window, !cfg.options.hide_menu),
        "customWindowTitle" => {
            let title = cfg
                .options
                .custom_window_title
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "Pear Desktop".to_string());
            window.set_title(&title);
        }
        "tray" => {
            if cfg.options.tray && tray.is_none() {
                let lang = Language::from_opt(cfg.options.language.as_deref());
                *tray = AppTray::create(lang);
            } else if !cfg.options.tray {
                *tray = None;
            }
        }
        _ => {}
    }
    sync_frontend_config(webview, config_store);
}

#[allow(clippy::too_many_arguments)]
fn handle_menu_action(
    action: MenuAction,
    window: &tao::window::Window,
    webview: &wry::WebView,
    config_store: &ConfigStore,
    plugin_mgr: &Arc<PluginRuntimeManager>,
    menu_bar: &AppMenuBar,
    tray: &mut Option<AppTray>,
    shortcuts_bridge: &mut GlobalShortcutsBridge,
    media_controls: &mut Option<OsMediaControls>,
    cmd_tx: &mpsc::UnboundedSender<PlayerControlCommand>,
) {
    match action {
        MenuAction::OpenSettings => {
            handle_control_cmd(
                PlayerControlCommand::OpenSettings,
                window,
                webview,
                config_store,
            );
        }
        MenuAction::TogglePlugin(id) => {
            let next = config_store.update(|c| {
                let target = !c.is_plugin_enabled(&id);
                c.set_plugin_enabled(&id, target);
                target
            });
            info!("Toggled plugin {} -> {}", id, next);
            on_plugin_config_changed(
                &id,
                window,
                webview,
                config_store,
                plugin_mgr,
                menu_bar,
                shortcuts_bridge,
                media_controls,
                cmd_tx,
            );
        }
        MenuAction::ToggleOption(key) => {
            let current = config_store.get();
            let cur_val = match key {
                "alwaysOnTop" => current.options.always_on_top,
                "tray" => current.options.tray,
                "startAtLogin" => current.options.start_at_login,
                "resumeOnStart" => current.options.resume_on_start,
                "removeUpgradeButton" => current.options.remove_upgrade_button,
                "hideMenu" => current.options.hide_menu,
                _ => false,
            };
            config_store.set_option_value(key, &serde_json::Value::Bool(!cur_val));
            apply_runtime_options(key, window, webview, config_store, menu_bar, tray);
        }
        MenuAction::AddTheme => pick_and_add_theme(webview, config_store),
        MenuAction::Reload => {
            let _ = webview.evaluate_script("location.reload();");
        }
        MenuAction::ToggleDevTools => {
            if webview.is_devtools_open() {
                webview.close_devtools();
            } else {
                webview.open_devtools();
            }
        }
        MenuAction::ToggleFullscreen => {
            let is_fs = window.fullscreen().is_some();
            window.set_fullscreen(if is_fs {
                None
            } else {
                Some(Fullscreen::Borderless(None))
            });
        }
        MenuAction::GoBack => {
            handle_control_cmd(PlayerControlCommand::GoBack, window, webview, config_store);
        }
        MenuAction::GoForward => {
            handle_control_cmd(
                PlayerControlCommand::GoForward,
                window,
                webview,
                config_store,
            );
        }
        MenuAction::GoHome => {
            handle_control_cmd(
                PlayerControlCommand::Navigate(crate::config::DEFAULT_YTM_URL.to_string()),
                window,
                webview,
                config_store,
            );
        }
        MenuAction::About => {
            let _ = open::that(crate::plugins::discord::GITHUB_URL);
        }
        MenuAction::Quit => {}
    }
}

fn pick_and_add_theme(webview: &wry::WebView, config_store: &ConfigStore) {
    if let Some(path) = rfd::FileDialog::new()
        .add_filter("CSS Theme", &["css"])
        .pick_file()
    {
        let p = path.to_string_lossy().into_owned();
        config_store.update(|c| {
            if !c.options.themes.contains(&p) {
                c.options.themes.push(p);
            }
        });
        sync_frontend_config(webview, config_store);
    }
}

fn sync_frontend_config(webview: &wry::WebView, config_store: &ConfigStore) {
    let cfg = config_store.get();
    let themes = config_store.load_theme_css();
    let js = frontend::build_sync_state_js(&cfg, &themes);
    let _ = webview.evaluate_script(&js);
}

fn handle_control_cmd(
    cmd: PlayerControlCommand,
    window: &tao::window::Window,
    webview: &wry::WebView,
    config_store: &ConfigStore,
) {
    match &cmd {
        PlayerControlCommand::Reload | PlayerControlCommand::ForceReload => {
            let _ = webview.evaluate_script("location.reload();");
        }
        PlayerControlCommand::SetFullscreen(fs) => {
            window.set_fullscreen(if *fs {
                Some(Fullscreen::Borderless(None))
            } else {
                None
            });
            if let Some(js) = cmd.to_js() {
                let _ = webview.evaluate_script(&js);
            }
        }
        PlayerControlCommand::SyncConfig | PlayerControlCommand::InjectThemes => {
            sync_frontend_config(webview, config_store);
        }
        _ => {
            if let Some(js) = cmd.to_js() {
                let _ = webview.evaluate_script(&js);
            }
        }
    }
}

fn save_window_geometry(window: &tao::window::Window, config_store: &ConfigStore) {
    if window.is_minimized() {
        return;
    }
    let maximized = window.is_maximized();
    let scale = window.scale_factor();
    let size = window.inner_size().to_logical::<u32>(scale);
    let pos = window.outer_position().ok().map(|p| p.to_logical::<i32>(scale));

    config_store.update(|c| {
        c.window_maximized = maximized;
        if !maximized && size.width >= 300 && size.height >= 200 {
            c.window_size.width = size.width;
            c.window_size.height = size.height;
        }
        if !maximized && let Some(p) = pos {
            c.window_position.x = p.x;
            c.window_position.y = p.y;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_allowlists_block_unsafe_schemes_and_local_hosts_in_prod() {
        assert!(is_allowed_in_app_url("https://music.youtube.com/watch?v=abc", false));
        assert!(is_allowed_in_app_url("https://consent.google.com/ml", false));
        assert!(is_allowed_in_app_url("https://myaccount.google.com/", false));
        assert!(!is_allowed_in_app_url("http://127.0.0.1:8080", false));
        assert!(!is_allowed_in_app_url("about:blank", false));
        assert!(is_allowed_in_app_url("http://127.0.0.1:8080", true));
        assert!(is_allowed_in_app_url("about:blank", true));
        assert!(!is_allowed_in_app_url("https://evil.example", true));
        assert!(is_safe_external_url("https://github.com/YaPrivetik/pear-desktop-rs"));
        assert!(!is_safe_external_url("file:///C:/Windows/System32/cmd.exe"));
        assert!(!is_safe_external_url("javascript:alert(1)"));
        assert!(is_allowed_ipc_origin("https://music.youtube.com/watch?v=123", false));
        assert!(!is_allowed_ipc_origin("https://music.youtube.com.evil.example/frame", false));
        assert!(!is_allowed_ipc_origin("http://127.0.0.1.evil.example/", true));
    }
}
