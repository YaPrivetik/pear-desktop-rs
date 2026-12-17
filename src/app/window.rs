use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use global_hotkey::GlobalHotKeyEvent;
use muda::MenuEvent;
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::run_return::EventLoopExtRunReturn;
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
use crate::song_info::{LikeState, QueueItem, RepeatMode, SharedPlayerState, SongInfo, VolumeState};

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
    TrySuspendIfIdle(u64),
    TrimTrayMemory(u64),
    SmokeRunCheck,
    SmokeTimeout,
}

#[derive(Debug)]
enum PlayerStateUpdateMsg {
    Song(Box<SongInfo>),
    Position(f64),
    Playback { is_playing: bool, elapsed: Option<f64> },
    Volume(VolumeState),
    Queue(Vec<QueueItem>),
    LikeState(LikeState),
    Repeat(RepeatMode),
    Shuffle(bool),
}

#[derive(Default)]
struct TrayDietState {
    is_window_hidden: bool,
    is_playing: bool,
    is_webview_suspended: bool,
    suspend_generation: u64,
    trim_generation: u64,
    last_trim_at: Option<std::time::Instant>,
}

const SUSPEND_DEBOUNCE_SECS: u64 = 7;
const INITIAL_TRIM_DELAY_SECS: u64 = 3;
const PERIODIC_TRIM_INTERVAL_SECS: u64 = 300;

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
    event_loop.available_monitors().any(|m| {
        let scale = m.scale_factor();
        let phys_w = i32::try_from(((width as f64) * scale).round() as u64).unwrap_or(i32::MAX);
        let phys_h = i32::try_from(((height as f64) * scale).round() as u64).unwrap_or(i32::MAX);
        let win_right = x.saturating_add(phys_w);
        let win_bottom = y.saturating_add(phys_h);
        let pos = m.position();
        let size = m.size();
        let mon_w = i32::try_from(size.width).unwrap_or(i32::MAX);
        let mon_h = i32::try_from(size.height).unwrap_or(i32::MAX);
        let mon_right = pos.x.saturating_add(mon_w);
        let mon_bottom = pos.y.saturating_add(mon_h);
        let overlap_w = win_right.min(mon_right).saturating_sub(x.max(pos.x));
        let overlap_h = win_bottom.min(mon_bottom).saturating_sub(y.max(pos.y));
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

#[cfg(windows)]
fn ensure_webview2_runtime_env() {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
    };
    use windows::core::PCWSTR;

    if std::env::var_os("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER")
        .is_some_and(|v| !v.is_empty())
    {
        return;
    }

    let has_reg_pv = |root: HKEY, subkey: &str| -> bool {
        let subkey_w: Vec<u16> = OsStr::new(subkey).encode_wide().chain(Some(0)).collect();
        let val_w: Vec<u16> = OsStr::new("pv").encode_wide().chain(Some(0)).collect();
        let mut buf = [0u16; 64];
        let mut bytes = (buf.len() * std::mem::size_of::<u16>()) as u32;
        let status = unsafe {
            RegGetValueW(
                root,
                PCWSTR(subkey_w.as_ptr()),
                PCWSTR(val_w.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr() as *mut std::ffi::c_void),
                Some(&mut bytes),
            )
        };
        if status.is_err() {
            return false;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
        len > 0
    };

    if has_reg_pv(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
    ) || has_reg_pv(
        HKEY_CURRENT_USER,
        r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
    ) {
        return;
    }

    let mut roots = Vec::new();
    if let Some(pf86) = std::env::var_os("ProgramFiles(x86)") {
        roots.push(std::path::PathBuf::from(pf86).join(r"Microsoft\EdgeWebView\Application"));
    }
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        roots.push(std::path::PathBuf::from(pf).join(r"Microsoft\EdgeWebView\Application"));
    }

    let mut best: Option<(Vec<u64>, std::path::PathBuf)> = None;
    for root in roots {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() || !path.join("msedgewebview2.exe").is_file() {
                continue;
            }
            let name = entry.file_name();
            let parts: Vec<u64> = name
                .to_string_lossy()
                .split('.')
                .filter_map(|p| p.parse::<u64>().ok())
                .collect();
            if parts.is_empty() {
                continue;
            }
            if best.as_ref().is_none_or(|(b_parts, _)| parts > *b_parts) {
                best = Some((parts, path));
            }
        }
    }

    if let Some((_, folder)) = best {
        info!("Using fallback WebView2 runtime folder: {:?}", folder);
        // SAFETY: Called once during startup before tokio::runtime or worker threads are spawned.
        unsafe {
            std::env::set_var("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", &folder);
        }
    }
}

#[cfg(windows)]
fn resume_webview_if_suspended(webview: &wry::WebView, diet: &mut TrayDietState) {
    if !diet.is_webview_suspended {
        return;
    }
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3;
    use windows::core::Interface;
    use wry::WebViewExtWindows;

    if let Ok(wv3) = webview.webview().cast::<ICoreWebView2_3>() {
        unsafe {
            if let Err(e) = wv3.Resume() {
                warn!("WebView2 Resume failed: {}", e);
            }
        }
    }
    diet.is_webview_suspended = false;
}

#[cfg(not(windows))]
fn resume_webview_if_suspended(_webview: &wry::WebView, diet: &mut TrayDietState) {
    diet.is_webview_suspended = false;
}

#[cfg(windows)]
fn try_suspend_webview(webview: &wry::WebView, diet: &mut TrayDietState) {
    if diet.is_webview_suspended || !diet.is_window_hidden || diet.is_playing {
        return;
    }
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3;
    use webview2_com::TrySuspendCompletedHandler;
    use windows::core::Interface;
    use wry::WebViewExtWindows;

    let Ok(wv3) = webview.webview().cast::<ICoreWebView2_3>() else {
        return;
    };
    let handler = TrySuspendCompletedHandler::create(Box::new(|hr, is_suspended| {
        if let Err(e) = hr {
            warn!("WebView2 TrySuspend callback error: {}", e);
        } else if !is_suspended {
            tracing::debug!("WebView2 TrySuspend declined (is_suspended=false)");
        } else {
            tracing::debug!("WebView2 suspended in tray");
        }
        Ok(())
    }));
    unsafe {
        if let Err(e) = wv3.TrySuspend(&handler) {
            warn!("WebView2 TrySuspend call failed: {}", e);
            return;
        }
    }
    diet.is_webview_suspended = true;
}

#[cfg(not(windows))]
fn try_suspend_webview(_webview: &wry::WebView, _diet: &mut TrayDietState) {}

#[cfg(windows)]
fn collect_webview_pids(webview: &wry::WebView) -> Vec<u32> {
    use std::collections::HashSet;
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment8;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows::core::Interface;
    use wry::WebViewExtWindows;

    let mut pids = HashSet::new();
    if let Ok(env8) = webview.environment().cast::<ICoreWebView2Environment8>()
        && let Ok(collection) = unsafe { env8.GetProcessInfos() }
    {
        let mut count = 0u32;
        if unsafe { collection.Count(&mut count) }.is_ok() {
            for i in 0..count {
                if let Ok(info) = unsafe { collection.GetValueAtIndex(i) } {
                    let mut pid = 0i32;
                    if unsafe { info.ProcessId(&mut pid) }.is_ok() && pid > 0 {
                        pids.insert(pid as u32);
                    }
                }
            }
        }
    }

    if pids.is_empty() {
        let mut browser_pid = 0u32;
        if unsafe { webview.webview().BrowserProcessId(&mut browser_pid) }.is_ok()
            && browser_pid != 0
        {
            pids.insert(browser_pid);
            let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
            if let Ok(snap) = snap {
                let mut rows = Vec::new();
                let mut entry = PROCESSENTRY32W {
                    dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                    ..Default::default()
                };
                if unsafe { Process32FirstW(snap, &mut entry) }.is_ok() {
                    loop {
                        rows.push((entry.th32ProcessID, entry.th32ParentProcessID));
                        if unsafe { Process32NextW(snap, &mut entry) }.is_err() {
                            break;
                        }
                    }
                }
                unsafe {
                    let _ = CloseHandle(snap);
                }
                let mut added = true;
                while added {
                    added = false;
                    for &(pid, ppid) in &rows {
                        if pids.contains(&ppid) && pids.insert(pid) {
                            added = true;
                        }
                    }
                }
            }
        }
    }

    pids.into_iter().collect()
}

#[cfg(windows)]
fn trim_process_working_sets(pids: Vec<u32>) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
    use windows::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
    };

    unsafe {
        let _ = K32EmptyWorkingSet(GetCurrentProcess());
    }
    for pid in pids {
        unsafe {
            if let Ok(handle) = OpenProcess(
                PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                pid,
            ) {
                let _ = K32EmptyWorkingSet(handle);
                let _ = CloseHandle(handle);
            }
        }
    }
}

fn schedule_suspend_if_idle(diet: &mut TrayDietState, proxy: &EventLoopProxy<UserEvent>) {
    diet.suspend_generation = diet.suspend_generation.wrapping_add(1);
    let generation = diet.suspend_generation;
    let p = proxy.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(SUSPEND_DEBOUNCE_SECS)).await;
        let _ = p.send_event(UserEvent::TrySuspendIfIdle(generation));
    });
}

fn schedule_tray_trim(
    diet: &mut TrayDietState,
    proxy: &EventLoopProxy<UserEvent>,
    delay_secs: u64,
) {
    diet.trim_generation = diet.trim_generation.wrapping_add(1);
    let generation = diet.trim_generation;
    let p = proxy.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(delay_secs)).await;
        let _ = p.send_event(UserEvent::TrimTrayMemory(generation));
    });
}

fn set_window_and_webview_visible(
    window: &tao::window::Window,
    webview: &wry::WebView,
    visible: bool,
    diet: &mut TrayDietState,
    proxy: &EventLoopProxy<UserEvent>,
) {
    if visible {
        diet.suspend_generation = diet.suspend_generation.wrapping_add(1);
        diet.trim_generation = diet.trim_generation.wrapping_add(1);
        resume_webview_if_suspended(webview, diet);
        #[cfg(windows)]
        {
            use wry::{MemoryUsageLevel, WebViewExtWindows};
            let _ = webview.set_memory_usage_level(MemoryUsageLevel::Normal);
        }
        if window.is_minimized() {
            window.set_minimized(false);
        }
        window.set_visible(true);
        let _ = webview.set_visible(true);
        window.set_focus();
        diet.is_window_hidden = false;
    } else {
        let _ = webview.set_visible(false);
        #[cfg(windows)]
        {
            use wry::{MemoryUsageLevel, WebViewExtWindows};
            let _ = webview.set_memory_usage_level(MemoryUsageLevel::Low);
        }
        window.set_visible(false);
        diet.is_window_hidden = true;
        if diet.is_playing {
            schedule_tray_trim(diet, proxy, INITIAL_TRIM_DELAY_SECS);
        } else {
            schedule_suspend_if_idle(diet, proxy);
        }
    }
}

fn eval_script_resuming(
    webview: &wry::WebView,
    js: &str,
    diet: &mut TrayDietState,
) {
    resume_webview_if_suspended(webview, diet);
    let _ = webview.evaluate_script(js);
}

#[derive(Default)]
struct WakeBridge {
    proxy: Option<EventLoopProxy<UserEvent>>,
    pending: Vec<Option<String>>,
}

pub fn run(args: CliArgs) -> i32 {
    #[cfg(windows)]
    if !args.api_only {
        ensure_webview2_runtime_env();
    }

    let config_store = match &args.config_dir {
        Some(dir) => ConfigStore::load_from_dir(dir),
        None => ConfigStore::load_default(),
    };
    let cfg = config_store.get();
    let startup_url = cfg.effective_startup_url(args.url.as_deref());

    let wake_bridge = Arc::new(std::sync::Mutex::new(WakeBridge::default()));
    let mut instance_guard = if !args.smoke_test && !args.api_only {
        let wb = Arc::clone(&wake_bridge);
        match single_instance::acquire_or_forward(
            config_store.config_dir(),
            args.url.as_deref(),
            move |url| {
                let mut guard = wb.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(p) = &guard.proxy {
                    let _ = p.send_event(UserEvent::ExternalWake(url));
                } else {
                    guard.pending.push(url);
                }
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

    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(4)
        .thread_name("pear-rt")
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
    let (cmd_tx, mut cmd_rx) = mpsc::channel::<PlayerControlCommand>(256);
    let (notify_tx, mut notify_rx) = mpsc::channel::<BackendNotification>(256);
    let (state_tx, mut state_rx) = mpsc::channel::<PlayerStateUpdateMsg>(256);

    {
        let p = player.clone();
        tokio::spawn(async move {
            while let Some(msg) = state_rx.recv().await {
                match msg {
                    PlayerStateUpdateMsg::Song(song) => {
                        let _ = p.update_song(*song).await;
                    }
                    PlayerStateUpdateMsg::Position(elapsed) => p.update_position(elapsed).await,
                    PlayerStateUpdateMsg::Playback {
                        is_playing,
                        elapsed,
                    } => p.update_playback(is_playing, elapsed).await,
                    PlayerStateUpdateMsg::Volume(vol) => p.update_volume(vol).await,
                    PlayerStateUpdateMsg::Queue(items) => p.update_queue(items).await,
                    PlayerStateUpdateMsg::LikeState(st) => p.update_like_state(st).await,
                    PlayerStateUpdateMsg::Repeat(mode) => p.update_repeat(mode).await,
                    PlayerStateUpdateMsg::Shuffle(shuf) => p.update_shuffle(shuf).await,
                }
            }
        });
    }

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

    if !args.smoke_test {
        crate::updater::cleanup_old_executable();
        if cfg.options.auto_updates {
            let mgr = Arc::clone(&plugin_mgr);
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(5)).await;
                mgr.check_for_updates(false).await;
            });
        }
    }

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
        rt.block_on(plugin_mgr.shutdown());
        drop(_rt_guard);
        rt.shutdown_timeout(Duration::from_secs(2));
        return 0;
    }

    let mut event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy: EventLoopProxy<UserEvent> = event_loop.create_proxy();
    {
        let mut guard = wake_bridge.lock().unwrap_or_else(|e| e.into_inner());
        for url in guard.pending.drain(..) {
            let _ = proxy.send_event(UserEvent::ExternalWake(url));
        }
        guard.proxy = Some(proxy.clone());
    }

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
    let start_visible = !args.smoke_test && (cfg.options.app_visible || !cfg.options.tray);
    let mut win_builder = WindowBuilder::new()
        .with_title(window_title)
        .with_inner_size(LogicalSize::new(init_width, init_height))
        .with_always_on_top(cfg.options.always_on_top)
        .with_visible(start_visible);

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
        win_builder = win_builder.with_position(PhysicalPosition::new(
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
        } else if !cfg.window_maximized {
            window.set_inner_size(LogicalSize::new(init_width, init_height));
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
    let mut initial_shortcut_errors = Vec::new();
    if !args.smoke_test {
        initial_shortcut_errors = shortcuts_bridge.apply_config(&shortcuts_cfg);
    }

    let mut media_controls = if !args.smoke_test && cfg.is_plugin_enabled("taskbar-mediacontrol") {
        Some(OsMediaControls::new(raw_hwnd(&window), cmd_tx.clone()))
    } else {
        None
    };

    // WebView2 setup
    let themes = config_store.load_theme_css();
    let init_script =
        frontend::build_initialization_script_with_options(&cfg, &themes, allow_local_and_about);

    let mut web_context = WebContext::new(Some(config_store.webview_data_dir()));
    let wv_visible = !args.smoke_test && (start_visible || tray.is_none());
    let mut wv_builder = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_url(&startup_url)
        .with_visible(wv_visible)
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
            "--autoplay-policy=no-user-gesture-required \
             --disable-features=HardwareMediaKeyHandling,msWebOOUI,msPdfOOUI,msSmartScreenProtection,SpareRendererForSitePerProcess,BackForwardCache,Prerender2,MediaRouter,Translate,OptimizationHints \
             --disable-background-networking \
             --disable-component-update \
             --disable-domain-reliability \
             --disable-breakpad \
             --renderer-process-limit=2 \
             --disk-cache-size=67108864 \
             --media-cache-size=33554432",
        );
        if cfg.options.disable_hardware_acceleration {
            browser_args.push_str(" --disable-gpu --disable-gpu-compositing");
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
    let mut mini_player_restore: Option<MiniPlayerRestore> = None;
    let mut smoke_triggered = false;
    let mut last_geometry_save: Option<std::time::Instant> = None;
    let mut geometry_dirty = false;
    let mut cleanup_done = false;
    let mut exit_code: i32 = 0;
    let mut diet = TrayDietState {
        is_window_hidden: !wv_visible,
        ..Default::default()
    };
    if diet.is_window_hidden && !args.smoke_test {
        #[cfg(windows)]
        {
            use wry::{MemoryUsageLevel, WebViewExtWindows};
            let _ = webview.set_memory_usage_level(MemoryUsageLevel::Low);
        }
        schedule_suspend_if_idle(&mut diet, &proxy);
    }

    {
        #[allow(clippy::too_many_arguments)]
        fn run_cleanup(
            cleanup_done: &mut bool,
            save_geo: bool,
            window: &tao::window::Window,
            config_store: &ConfigStore,
            shortcuts_bridge: &mut GlobalShortcutsBridge,
            media_controls: &mut Option<OsMediaControls>,
            tray: &mut Option<AppTray>,
            instance_guard: &mut Option<single_instance::SingleInstanceGuard>,
        ) {
            if *cleanup_done {
                return;
            }
            *cleanup_done = true;
            if save_geo {
                save_window_geometry(window, config_store);
            }
            shortcuts_bridge.unregister_all();
            if let Some(mut mc) = media_controls.take() {
                mc.detach();
            }
            drop(tray.take());
            drop(instance_guard.take());
            MenuEvent::set_event_handler(None);
            TrayMenuEvent::set_event_handler(None);
            TrayIconEvent::set_event_handler::<fn(TrayIconEvent)>(None);
            GlobalHotKeyEvent::set_event_handler::<fn(GlobalHotKeyEvent)>(None);
        }

        event_loop.run_return(|event, _, control_flow| {
            *control_flow = ControlFlow::Wait;

            match event {
                Event::WindowEvent { event, .. } => match event {
                    WindowEvent::CloseRequested => {
                        let cur_cfg = config_store.get();
                        if cur_cfg.options.tray && tray.is_some() && !args.smoke_test {
                            if mini_player_restore.is_none() {
                                save_window_geometry(&window, &config_store);
                            }
                            geometry_dirty = false;
                            set_window_and_webview_visible(
                                &window,
                                &webview,
                                false,
                                &mut diet,
                                &proxy,
                            );
                        } else {
                            run_cleanup(
                                &mut cleanup_done,
                                !args.smoke_test && mini_player_restore.is_none(),
                                &window,
                                &config_store,
                                &mut shortcuts_bridge,
                                &mut media_controls,
                                &mut tray,
                                &mut instance_guard,
                            );
                            *control_flow = ControlFlow::Exit;
                        }
                    }
                    WindowEvent::Focused(focused) => {
                        plugin_mgr.set_window_focused(focused);
                    }
                    WindowEvent::Resized(_)
                    | WindowEvent::Moved(_)
                    | WindowEvent::ScaleFactorChanged { .. }
                        if !args.smoke_test && mini_player_restore.is_none() =>
                    {
                        geometry_dirty = true;
                        if last_geometry_save
                            .is_none_or(|t| t.elapsed() >= Duration::from_millis(500))
                        {
                            save_window_geometry(&window, &config_store);
                            last_geometry_save = Some(std::time::Instant::now());
                            geometry_dirty = false;
                        }
                    }
                    _ => {}
                },

                Event::UserEvent(user_ev) => match user_ev {
                    UserEvent::IpcRaw(raw) => match serde_json::from_str::<FrontendMessage>(&raw) {
                        Ok(msg) => {
                            let is_bridge_ready = matches!(msg, FrontendMessage::BridgeReady { .. });
                            handle_frontend_message(
                                msg,
                                &window,
                                &webview,
                                &config_store,
                                &state_tx,
                                &plugin_mgr,
                                &menu_bar,
                                &mut tray,
                                &mut shortcuts_bridge,
                                &mut media_controls,
                                &cmd_tx,
                                &proxy,
                                &mut diet,
                                &mut mini_player_restore,
                                args.smoke_test,
                                &mut smoke_triggered,
                                api_bound_addr,
                                &mut exit_code,
                                control_flow,
                            );
                            if is_bridge_ready && !initial_shortcut_errors.is_empty() {
                                push_runtime_status(
                                    &webview,
                                    &mut diet,
                                    serde_json::json!({ "shortcutErrors": initial_shortcut_errors }),
                                );
                            }
                        }
                        Err(e) => warn!("Malformed IPC message: {} ({})", e, raw),
                    },

                    UserEvent::Control(cmd) => {
                        handle_control_cmd(cmd, &window, &webview, &config_store, &mut diet);
                    }

                    UserEvent::BackendNotify(notif) => match notif {
                        BackendNotification::SponsorBlockSegments { video_id, segments } => {
                            let vid_js =
                                serde_json::to_string(&video_id).unwrap_or_else(|_| "\"\"".into());
                            let seg_js =
                                serde_json::to_string(&segments).unwrap_or_else(|_| "[]".into());
                            let js = format!(
                                "if (window.__PEAR_CONTROL__) window.__PEAR_CONTROL__.onSponsorBlockSegments({vid_js}, {seg_js});"
                            );
                            eval_script_resuming(&webview, &js, &mut diet);
                        }
                        BackendNotification::LyricsLoaded(res) => {
                            let res_js =
                                serde_json::to_string(&res).unwrap_or_else(|_| "null".into());
                            let js = format!(
                                "if (window.__PEAR_CONTROL__) window.__PEAR_CONTROL__.onLyricsResult({res_js});"
                            );
                            eval_script_resuming(&webview, &js, &mut diet);
                        }
                        BackendNotification::DownloadProgress {
                            video_id,
                            title,
                            percent,
                            status,
                        } => {
                            let vid_js =
                                serde_json::to_string(&video_id).unwrap_or_else(|_| "\"\"".into());
                            let title_js =
                                serde_json::to_string(&title).unwrap_or_else(|_| "\"\"".into());
                            let st_js =
                                serde_json::to_string(&status).unwrap_or_else(|_| "\"\"".into());
                            let js = format!(
                                "if (window.__PEAR_CONTROL__ && window.__PEAR_CONTROL__.onDownloadProgress) window.__PEAR_CONTROL__.onDownloadProgress({vid_js}, {title_js}, {percent}, {st_js});"
                            );
                            eval_script_resuming(&webview, &js, &mut diet);
                        }
                        BackendNotification::DownloadFinished {
                            video_id,
                            ok,
                            message,
                        } => {
                            let vid_js =
                                serde_json::to_string(&video_id).unwrap_or_else(|_| "\"\"".into());
                            let msg_js =
                                serde_json::to_string(&message).unwrap_or_else(|_| "\"\"".into());
                            let js = format!(
                                "if (window.__PEAR_CONTROL__) {{ window.__PEAR_CONTROL__.onDownloadFinished({ok}, {msg_js}, {vid_js}); }}"
                            );
                            eval_script_resuming(&webview, &js, &mut diet);
                        }
                        BackendNotification::ApiServerStatus { bound_addr, error } => {
                            api_bound_addr = bound_addr;
                            let patch = serde_json::json!({
                                "apiServer": {
                                    "boundAddr": bound_addr.map(|a| a.to_string()),
                                    "error": error,
                                }
                            });
                            push_runtime_status(&webview, &mut diet, patch);
                        }
                        BackendNotification::ScrobbleStatus { ok, message } => {
                            let patch = serde_json::json!({
                                "lastScrobble": {
                                    "ok": ok,
                                    "message": message,
                                }
                            });
                            push_runtime_status(&webview, &mut diet, patch);
                        }
                        BackendNotification::HistoryData { entries, total } => {
                            let payload = serde_json::json!({
                                "entries": entries,
                                "total": total,
                            });
                            let p_js =
                                serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into());
                            let js = format!(
                                "if (window.__PEAR_CONTROL__ && window.__PEAR_CONTROL__.onHistoryData) window.__PEAR_CONTROL__.onHistoryData({p_js});"
                            );
                            eval_script_resuming(&webview, &js, &mut diet);
                        }
                        BackendNotification::Toast {
                            message,
                            duration_ms,
                        } => {
                            let msg_js =
                                serde_json::to_string(&message).unwrap_or_else(|_| "\"\"".into());
                            let js = format!(
                                "if (window.__PEAR_CONTROL__ && window.__PEAR_CONTROL__.showToast) window.__PEAR_CONTROL__.showToast({msg_js}, {duration_ms});"
                            );
                            eval_script_resuming(&webview, &js, &mut diet);
                        }
                        BackendNotification::UpdateStatus {
                            checking,
                            available,
                            error,
                            manual,
                        } => {
                            let payload = serde_json::json!({
                                "checking": checking,
                                "available": available,
                                "error": error,
                                "manual": manual,
                            });
                            let p_js =
                                serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into());
                            let js = format!(
                                "if (window.__PEAR_CONTROL__ && window.__PEAR_CONTROL__.onUpdateStatus) window.__PEAR_CONTROL__.onUpdateStatus({p_js});"
                            );
                            eval_script_resuming(&webview, &js, &mut diet);
                        }
                        BackendNotification::RestartForUpdate(exe_path) => {
                            run_cleanup(
                                &mut cleanup_done,
                                !args.smoke_test && mini_player_restore.is_none(),
                                &window,
                                &config_store,
                                &mut shortcuts_bridge,
                                &mut media_controls,
                                &mut tray,
                                &mut instance_guard,
                            );
                            let _ = std::process::Command::new(&exe_path).spawn();
                            *control_flow = ControlFlow::Exit;
                        }
                    },

                    UserEvent::Menu(menu_id) => {
                        if let Some(action) = menu_bar.actions.get(&menu_id).cloned() {
                            if matches!(action, MenuAction::Quit) {
                                run_cleanup(
                                    &mut cleanup_done,
                                    !args.smoke_test && mini_player_restore.is_none(),
                                    &window,
                                    &config_store,
                                    &mut shortcuts_bridge,
                                    &mut media_controls,
                                    &mut tray,
                                    &mut instance_guard,
                                );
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
                                    &mut diet,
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
                                        &mut diet,
                                    );
                                }
                                TrayAction::Previous => {
                                    handle_control_cmd(
                                        PlayerControlCommand::Previous,
                                        &window,
                                        &webview,
                                        &config_store,
                                        &mut diet,
                                    );
                                }
                                TrayAction::Next => {
                                    handle_control_cmd(
                                        PlayerControlCommand::Next,
                                        &window,
                                        &webview,
                                        &config_store,
                                        &mut diet,
                                    );
                                }
                                TrayAction::Like => {
                                    handle_control_cmd(
                                        PlayerControlCommand::Like,
                                        &window,
                                        &webview,
                                        &config_store,
                                        &mut diet,
                                    );
                                }
                                TrayAction::Dislike => {
                                    handle_control_cmd(
                                        PlayerControlCommand::Dislike,
                                        &window,
                                        &webview,
                                        &config_store,
                                        &mut diet,
                                    );
                                }
                                TrayAction::ShowHide => {
                                    let show = !(window.is_visible() && !window.is_minimized());
                                    if !show {
                                        if mini_player_restore.is_none() {
                                            save_window_geometry(&window, &config_store);
                                        }
                                        geometry_dirty = false;
                                    }
                                    set_window_and_webview_visible(
                                        &window,
                                        &webview,
                                        show,
                                        &mut diet,
                                        &proxy,
                                    );
                                }
                                TrayAction::Settings => {
                                    set_window_and_webview_visible(
                                        &window,
                                        &webview,
                                        true,
                                        &mut diet,
                                        &proxy,
                                    );
                                    handle_control_cmd(
                                        PlayerControlCommand::OpenSettings,
                                        &window,
                                        &webview,
                                        &config_store,
                                        &mut diet,
                                    );
                                }
                                TrayAction::Quit => {
                                    run_cleanup(
                                        &mut cleanup_done,
                                        !args.smoke_test && mini_player_restore.is_none(),
                                        &window,
                                        &config_store,
                                        &mut shortcuts_bridge,
                                        &mut media_controls,
                                        &mut tray,
                                        &mut instance_guard,
                                    );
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
                                &mut diet,
                            );
                        } else {
                            let show = !(window.is_visible() && !window.is_minimized());
                            if !show {
                                if mini_player_restore.is_none() {
                                    save_window_geometry(&window, &config_store);
                                }
                                geometry_dirty = false;
                            }
                            set_window_and_webview_visible(
                                &window,
                                &webview,
                                show,
                                &mut diet,
                                &proxy,
                            );
                        }
                    }

                    UserEvent::HotKey(hk_ev) => {
                        if let Some(cmd) = shortcuts_bridge.command_for_event(&hk_ev) {
                            handle_control_cmd(cmd, &window, &webview, &config_store, &mut diet);
                        }
                    }

                    UserEvent::ExternalWake(url_opt) => {
                        set_window_and_webview_visible(
                            &window,
                            &webview,
                            true,
                            &mut diet,
                            &proxy,
                        );
                        if let Some(raw_url) = url_opt {
                            let normalized = crate::config::normalize_ytm_url(&raw_url);
                            if is_ytm_url(&normalized) {
                                handle_control_cmd(
                                    PlayerControlCommand::Navigate(normalized),
                                    &window,
                                    &webview,
                                    &config_store,
                                    &mut diet,
                                );
                            }
                        }
                    }

                    UserEvent::TrySuspendIfIdle(generation) => {
                        if generation == diet.suspend_generation
                            && diet.is_window_hidden
                            && !diet.is_playing
                            && !diet.is_webview_suspended
                        {
                            try_suspend_webview(&webview, &mut diet);
                        }
                    }

                    UserEvent::TrimTrayMemory(generation) => {
                        if generation == diet.trim_generation
                            && diet.is_window_hidden
                            && !diet.is_webview_suspended
                        {
                            let due = diet.last_trim_at.is_none_or(|t| {
                                t.elapsed() >= Duration::from_secs(PERIODIC_TRIM_INTERVAL_SECS)
                            });
                            if due {
                                diet.last_trim_at = Some(std::time::Instant::now());
                                #[cfg(windows)]
                                {
                                    let pids = collect_webview_pids(&webview);
                                    tokio::task::spawn_blocking(move || {
                                        trim_process_working_sets(pids);
                                    });
                                }
                            }
                            if diet.is_playing {
                                schedule_tray_trim(&mut diet, &proxy, PERIODIC_TRIM_INTERVAL_SECS);
                            }
                        }
                    }

                    UserEvent::SmokeRunCheck => {
                        if let Some(js) = PlayerControlCommand::RunSmokeCheck.to_js() {
                            eval_script_resuming(&webview, &js, &mut diet);
                        }
                    }

                    UserEvent::SmokeTimeout => {
                        eprintln!(
                            "SMOKE_TEST_FAIL: timed out after {}s",
                            args.smoke_timeout_secs
                        );
                        exit_code = 1;
                        run_cleanup(
                            &mut cleanup_done,
                            false,
                            &window,
                            &config_store,
                            &mut shortcuts_bridge,
                            &mut media_controls,
                            &mut tray,
                            &mut instance_guard,
                        );
                        *control_flow = ControlFlow::Exit;
                    }
                },

                Event::MainEventsCleared if geometry_dirty && mini_player_restore.is_none() => {
                    let due_now = last_geometry_save
                        .is_none_or(|t| t.elapsed() >= Duration::from_millis(500));
                    if due_now {
                        save_window_geometry(&window, &config_store);
                        last_geometry_save = Some(std::time::Instant::now());
                        geometry_dirty = false;
                    } else if let Some(last) = last_geometry_save {
                        *control_flow =
                            ControlFlow::WaitUntil(last + Duration::from_millis(500));
                    }
                }

                Event::LoopDestroyed => {
                    run_cleanup(
                        &mut cleanup_done,
                        !args.smoke_test && mini_player_restore.is_none(),
                        &window,
                        &config_store,
                        &mut shortcuts_bridge,
                        &mut media_controls,
                        &mut tray,
                        &mut instance_guard,
                    );
                }

                _ => {}
            }
        });

        run_cleanup(
            &mut cleanup_done,
            !args.smoke_test && mini_player_restore.is_none(),
            &window,
            &config_store,
            &mut shortcuts_bridge,
            &mut media_controls,
            &mut tray,
            &mut instance_guard,
        );
    }

    drop(webview);
    drop(window);
    rt.block_on(plugin_mgr.shutdown());
    drop(_rt_guard);
    rt.shutdown_timeout(Duration::from_secs(2));
    exit_code
}

#[allow(clippy::too_many_arguments)]
fn handle_frontend_message(
    msg: FrontendMessage,
    window: &tao::window::Window,
    webview: &wry::WebView,
    config_store: &ConfigStore,
    state_tx: &mpsc::Sender<PlayerStateUpdateMsg>,
    plugin_mgr: &Arc<PluginRuntimeManager>,
    menu_bar: &AppMenuBar,
    tray: &mut Option<AppTray>,
    shortcuts_bridge: &mut GlobalShortcutsBridge,
    media_controls: &mut Option<OsMediaControls>,
    cmd_tx: &mpsc::Sender<PlayerControlCommand>,
    proxy: &EventLoopProxy<UserEvent>,
    diet: &mut TrayDietState,
    mini_player_restore: &mut Option<MiniPlayerRestore>,
    smoke_test: bool,
    smoke_triggered: &mut bool,
    api_bound_addr: Option<SocketAddr>,
    exit_code: &mut i32,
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
            if let Some(is_paused) = song.is_paused {
                diet.is_playing = !is_paused;
                if diet.is_playing {
                    diet.suspend_generation = diet.suspend_generation.wrapping_add(1);
                    resume_webview_if_suspended(webview, diet);
                } else if diet.is_window_hidden && !smoke_test {
                    schedule_suspend_if_idle(diet, proxy);
                }
            }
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
            let _ = state_tx.try_send(PlayerStateUpdateMsg::Song(Box::new(song)));
        }
        FrontendMessage::TimeUpdate { elapsed } => {
            let _ = state_tx.try_send(PlayerStateUpdateMsg::Position(elapsed));
        }
        FrontendMessage::PlaybackStateUpdate { is_playing, elapsed } => {
            diet.is_playing = is_playing;
            if is_playing {
                diet.suspend_generation = diet.suspend_generation.wrapping_add(1);
                resume_webview_if_suspended(webview, diet);
                if diet.is_window_hidden && !smoke_test {
                    schedule_tray_trim(diet, proxy, INITIAL_TRIM_DELAY_SECS);
                }
            } else if diet.is_window_hidden && !smoke_test {
                schedule_suspend_if_idle(diet, proxy);
            }
            if let Some(mc) = media_controls.as_mut() {
                mc.update_playback(is_playing, elapsed.unwrap_or(0.0));
            }
            let _ = state_tx.try_send(PlayerStateUpdateMsg::Playback {
                is_playing,
                elapsed,
            });
        }
        FrontendMessage::VolumeUpdate { volume } => {
            let _ = state_tx.try_send(PlayerStateUpdateMsg::Volume(volume));
        }
        FrontendMessage::QueueUpdate { items } => {
            let _ = state_tx.try_send(PlayerStateUpdateMsg::Queue(items));
        }
        FrontendMessage::LikeStateUpdate { state } => {
            let _ = state_tx.try_send(PlayerStateUpdateMsg::LikeState(state));
        }
        FrontendMessage::RepeatModeUpdate { mode } => {
            let _ = state_tx.try_send(PlayerStateUpdateMsg::Repeat(mode));
        }
        FrontendMessage::ShuffleUpdate { shuffle } => {
            let _ = state_tx.try_send(PlayerStateUpdateMsg::Shuffle(shuffle));
        }
        FrontendMessage::RequestInitState => {
            sync_frontend_config(webview, config_store, diet);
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
                    diet,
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
                diet,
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
                diet,
            );
        }
        FrontendMessage::AddThemeFile => {
            pick_and_add_theme(webview, config_store, diet);
        }
        FrontendMessage::RemoveThemeFile { path } => {
            config_store.update(|c| c.options.themes.retain(|t| t != &path));
            sync_frontend_config(webview, config_store, diet);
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
        FrontendMessage::PickDownloadFolder => {
            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                let path_str = dir.to_string_lossy().into_owned();
                config_store.update(|c| {
                    c.merge_plugin_patch(
                        "downloader",
                        &serde_json::json!({ "downloadFolder": path_str }),
                    );
                });
                sync_frontend_config(webview, config_store, diet);
            }
        }
        FrontendMessage::CancelDownload { video_id } => {
            let mgr = Arc::clone(plugin_mgr);
            tokio::spawn(async move {
                mgr.cancel_download(&video_id).await;
            });
        }
        FrontendMessage::LastFmStartAuth => {
            let mgr = Arc::clone(plugin_mgr);
            tokio::spawn(async move {
                mgr.start_lastfm_auth().await;
            });
        }
        FrontendMessage::LastFmFinishAuth => {
            let mgr = Arc::clone(plugin_mgr);
            let p = proxy.clone();
            tokio::spawn(async move {
                if mgr.finish_lastfm_auth().await {
                    let _ = p.send_event(UserEvent::Control(PlayerControlCommand::SyncConfig));
                }
            });
        }
        FrontendMessage::CopyApiToken { client_id } => {
            let secret = crate::plugins::api_server::ensure_secret(config_store);
            let cid = client_id
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "pear-ui-client".to_string());
            config_store.update(|cfg| {
                let mut api_cfg: crate::plugins::api_server::ApiServerConfig =
                    cfg.plugin_config("api-server");
                if !api_cfg.authorized_clients.contains(&cid)
                    && api_cfg.authorized_clients.len()
                        < crate::plugins::api_server::MAX_AUTHORIZED_CLIENTS
                {
                    api_cfg.authorized_clients.push(cid.clone());
                    cfg.set_plugin_config("api-server", &api_cfg);
                }
            });
            let token = crate::plugins::api_server::issue_token(&secret, &cid);
            let msg_js = match copy_to_clipboard(&token) {
                Ok(()) => serde_json::json!("Bearer token copied to clipboard"),
                Err(e) => serde_json::json!(format!("Clipboard error: {e}")),
            };
            sync_frontend_config(webview, config_store, diet);
            let js = format!(
                "if (window.__PEAR_CONTROL__ && window.__PEAR_CONTROL__.showToast) window.__PEAR_CONTROL__.showToast({msg_js}, 2600);"
            );
            eval_script_resuming(webview, &js, diet);
        }
        FrontendMessage::RevokeApiClient { client_id } => {
            config_store.update(|cfg| {
                let mut api_cfg: crate::plugins::api_server::ApiServerConfig =
                    cfg.plugin_config("api-server");
                api_cfg.authorized_clients.retain(|c| c != &client_id);
                cfg.set_plugin_config("api-server", &api_cfg);
            });
            sync_frontend_config(webview, config_store, diet);
        }
        FrontendMessage::ClearApiClients => {
            config_store.update(|cfg| {
                let mut api_cfg: crate::plugins::api_server::ApiServerConfig =
                    cfg.plugin_config("api-server");
                api_cfg.authorized_clients.clear();
                cfg.set_plugin_config("api-server", &api_cfg);
            });
            sync_frontend_config(webview, config_store, diet);
        }
        FrontendMessage::CopyText { text } => {
            let safe: String = text.chars().take(65_536).collect();
            let _ = copy_to_clipboard(&safe);
        }
        FrontendMessage::SetMiniPlayer { enabled } => {
            apply_mini_player_mode(
                enabled,
                window,
                webview,
                config_store,
                menu_bar,
                diet,
                mini_player_restore,
            );
        }
        FrontendMessage::RequestHistory { query, limit } => {
            let mgr = Arc::clone(plugin_mgr);
            tokio::spawn(async move {
                mgr.query_history(query, limit).await;
            });
        }
        FrontendMessage::ExportHistory { format } => {
            let mgr = Arc::clone(plugin_mgr);
            let p = proxy.clone();
            tokio::spawn(async move {
                let (ext, content) = mgr.export_history_content(&format).await;
                let default_name = format!("pear-history.{ext}");
                let saved = tokio::task::spawn_blocking(move || {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_file_name(&default_name)
                        .add_filter(ext.to_ascii_uppercase(), &[ext])
                        .save_file()
                    {
                        std::fs::write(&path, content)
                            .map(|_| Some(path.display().to_string()))
                            .map_err(|e| format!("Failed to save export: {e}"))
                    } else {
                        Ok(None)
                    }
                })
                .await
                .unwrap_or_else(|e| Err(format!("Export task failed: {e}")));
                match saved {
                    Ok(Some(path_str)) => {
                        let _ = mgr.notify_tx.try_send(BackendNotification::Toast {
                            message: format!("Exported history: {path_str}"),
                            duration_ms: 3000,
                        });
                    }
                    Ok(None) => {}
                    Err(e) => {
                        let _ = mgr.notify_tx.try_send(BackendNotification::Toast {
                            message: e,
                            duration_ms: 3500,
                        });
                    }
                }
                let _ = p;
            });
        }
        FrontendMessage::ClearHistory => {
            let mgr = Arc::clone(plugin_mgr);
            tokio::spawn(async move {
                mgr.clear_history().await;
            });
        }
        FrontendMessage::CheckForUpdates => {
            let mgr = Arc::clone(plugin_mgr);
            tokio::spawn(async move {
                mgr.check_for_updates(true).await;
            });
        }
        FrontendMessage::InstallUpdate { download_url } => {
            let mgr = Arc::clone(plugin_mgr);
            tokio::spawn(async move {
                mgr.install_update(download_url).await;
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
                *exit_code = 1;
                *control_flow = ControlFlow::Exit;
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
    cmd_tx: &mpsc::Sender<PlayerControlCommand>,
    diet: &mut TrayDietState,
) {
    let cfg = config_store.get();
    menu_bar.sync_checks(&cfg);
    sync_frontend_config(webview, config_store, diet);
    plugin_mgr.notify_config_changed();

    if plugin_id == "api-server" {
        let mgr = Arc::clone(plugin_mgr);
        tokio::spawn(async move {
            mgr.reconcile_api_server().await;
        });
    } else if plugin_id == "shortcuts" {
        let sc: ShortcutsConfig = cfg.plugin_config("shortcuts");
        let errs = shortcuts_bridge.apply_config(&sc);
        push_runtime_status(webview, diet, serde_json::json!({ "shortcutErrors": errs }));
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
    diet: &mut TrayDietState,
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
    sync_frontend_config(webview, config_store, diet);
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
    cmd_tx: &mpsc::Sender<PlayerControlCommand>,
    diet: &mut TrayDietState,
) {
    match action {
        MenuAction::OpenSettings => {
            handle_control_cmd(
                PlayerControlCommand::OpenSettings,
                window,
                webview,
                config_store,
                diet,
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
                diet,
            );
        }
        MenuAction::ToggleOption(key) => {
            if key == "startMinimized" {
                let current = config_store.get();
                let next_visible = !current.options.app_visible;
                config_store.set_option_value("appVisible", &serde_json::Value::Bool(next_visible));
                if !next_visible && !current.options.tray {
                    config_store.set_option_value("tray", &serde_json::Value::Bool(true));
                    apply_runtime_options("tray", window, webview, config_store, menu_bar, tray, diet);
                } else {
                    apply_runtime_options("appVisible", window, webview, config_store, menu_bar, tray, diet);
                }
            } else {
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
                apply_runtime_options(key, window, webview, config_store, menu_bar, tray, diet);
            }
        }
        MenuAction::AddTheme => pick_and_add_theme(webview, config_store, diet),
        MenuAction::Reload => {
            eval_script_resuming(webview, "location.reload();", diet);
        }
        MenuAction::ToggleDevTools => {
            #[cfg(any(debug_assertions, feature = "devtools"))]
            {
                resume_webview_if_suspended(webview, diet);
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
            handle_control_cmd(
                PlayerControlCommand::GoBack,
                window,
                webview,
                config_store,
                diet,
            );
        }
        MenuAction::GoForward => {
            handle_control_cmd(
                PlayerControlCommand::GoForward,
                window,
                webview,
                config_store,
                diet,
            );
        }
        MenuAction::GoHome => {
            handle_control_cmd(
                PlayerControlCommand::Navigate(crate::config::DEFAULT_YTM_URL.to_string()),
                window,
                webview,
                config_store,
                diet,
            );
        }
        MenuAction::About => {
            let _ = open::that(crate::plugins::discord::GITHUB_URL);
        }
        MenuAction::Quit => {}
    }
}

fn pick_and_add_theme(
    webview: &wry::WebView,
    config_store: &ConfigStore,
    diet: &mut TrayDietState,
) {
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
        sync_frontend_config(webview, config_store, diet);
    }
}

fn push_runtime_status(
    webview: &wry::WebView,
    diet: &mut TrayDietState,
    patch: serde_json::Value,
) {
    let js_val = serde_json::to_string(&patch).unwrap_or_else(|_| "{}".into());
    let js = format!(
        "if (window.__PEAR_CONTROL__ && window.__PEAR_CONTROL__.onRuntimeStatus) window.__PEAR_CONTROL__.onRuntimeStatus({js_val});"
    );
    eval_script_resuming(webview, &js, diet);
}

#[derive(Debug, Clone)]
struct MiniPlayerRestore {
    inner_size: LogicalSize<u32>,
    outer_pos: Option<PhysicalPosition<i32>>,
    always_on_top: bool,
    hide_menu: bool,
    maximized: bool,
}

fn apply_mini_player_mode(
    enabled: bool,
    window: &tao::window::Window,
    webview: &wry::WebView,
    config_store: &ConfigStore,
    menu_bar: &AppMenuBar,
    diet: &mut TrayDietState,
    restore_slot: &mut Option<MiniPlayerRestore>,
) {
    let cfg = config_store.get();
    if enabled {
        if restore_slot.is_none() {
            let scale = window.scale_factor();
            let size = window.inner_size().to_logical::<u32>(scale);
            *restore_slot = Some(MiniPlayerRestore {
                inner_size: LogicalSize::new(size.width.max(480), size.height.max(360)),
                outer_pos: window.outer_position().ok(),
                always_on_top: cfg.options.always_on_top,
                hide_menu: cfg.options.hide_menu,
                maximized: window.is_maximized(),
            });
        }
        if window.is_maximized() {
            window.set_maximized(false);
        }
        if window.fullscreen().is_some() {
            window.set_fullscreen(None);
        }
        let mini_cfg: serde_json::Value = cfg.plugin_config("mini-player");
        let aot = mini_cfg
            .get("alwaysOnTop")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        menu_bar.set_visible(window, false);
        window.set_always_on_top(aot);
        window.set_inner_size(LogicalSize::new(380u32, 136u32));
    } else if let Some(prev) = restore_slot.take() {
        menu_bar.set_visible(window, !prev.hide_menu);
        window.set_always_on_top(prev.always_on_top);
        window.set_inner_size(prev.inner_size);
        if let Some(pos) = prev.outer_pos
            && pos.x > -30000
            && pos.y > -30000
        {
            window.set_outer_position(pos);
        }
        if prev.maximized {
            window.set_maximized(true);
        }
    }
    let js = format!(
        "if (window.__PEAR_CONTROL__ && window.__PEAR_CONTROL__.onMiniPlayerChanged) window.__PEAR_CONTROL__.onMiniPlayerChanged({enabled});"
    );
    eval_script_resuming(webview, &js, diet);
}

#[cfg(windows)]
fn copy_to_clipboard(text: &str) -> Result<(), String> {
    use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
    };

    const CF_UNICODETEXT_FMT: u32 = 13;

    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    let byte_len = wide.len().saturating_mul(std::mem::size_of::<u16>());

    unsafe {
        let hmem: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, byte_len)
            .map_err(|e| format!("GlobalAlloc failed: {e}"))?;
        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            let _ = GlobalFree(Some(hmem));
            return Err("GlobalLock returned null".to_string());
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        let _ = GlobalUnlock(hmem);

        if let Err(e) = OpenClipboard(None) {
            let _ = GlobalFree(Some(hmem));
            return Err(format!("OpenClipboard failed: {e}"));
        }
        let _ = EmptyClipboard();
        let set_res = SetClipboardData(CF_UNICODETEXT_FMT, Some(HANDLE(hmem.0)));
        let _ = CloseClipboard();
        if let Err(e) = set_res {
            let _ = GlobalFree(Some(hmem));
            return Err(format!("SetClipboardData failed: {e}"));
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn copy_to_clipboard(_text: &str) -> Result<(), String> {
    Err("Clipboard unsupported on this platform".to_string())
}

fn sync_frontend_config(
    webview: &wry::WebView,
    config_store: &ConfigStore,
    diet: &mut TrayDietState,
) {
    let cfg = config_store.get();
    let themes = config_store.load_theme_css();
    let js = frontend::build_sync_state_js(&cfg, &themes);
    eval_script_resuming(webview, &js, diet);
}

fn handle_control_cmd(
    cmd: PlayerControlCommand,
    window: &tao::window::Window,
    webview: &wry::WebView,
    config_store: &ConfigStore,
    diet: &mut TrayDietState,
) {
    match &cmd {
        PlayerControlCommand::Reload | PlayerControlCommand::ForceReload => {
            eval_script_resuming(webview, "location.reload();", diet);
        }
        PlayerControlCommand::SetFullscreen(fs) => {
            window.set_fullscreen(if *fs {
                Some(Fullscreen::Borderless(None))
            } else {
                None
            });
            if let Some(js) = cmd.to_js() {
                eval_script_resuming(webview, &js, diet);
            }
        }
        PlayerControlCommand::SyncConfig | PlayerControlCommand::InjectThemes => {
            sync_frontend_config(webview, config_store, diet);
        }
        _ => {
            if let Some(js) = cmd.to_js() {
                eval_script_resuming(webview, &js, diet);
            }
        }
    }
}

fn save_window_geometry(window: &tao::window::Window, config_store: &ConfigStore) {
    if window.is_minimized() || window.fullscreen().is_some() {
        return;
    }
    let maximized = window.is_maximized();
    let scale = window.scale_factor();
    let size = window.inner_size().to_logical::<u32>(scale);
    let pos = window.outer_position().ok();

    config_store.update(|c| {
        c.window_maximized = maximized;
        if !maximized && size.width >= 300 && size.height >= 200 {
            c.window_size.width = size.width;
            c.window_size.height = size.height;
        }
        if !maximized
            && let Some(p) = pos
            && p.x > -30000
            && p.y > -30000
        {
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
