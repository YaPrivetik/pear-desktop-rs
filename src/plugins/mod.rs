pub mod api_server;
pub mod auto_pause;
pub mod discord;
pub mod do_not_track;
pub mod downloader;
pub mod integrations;
pub mod local_history;
pub mod notifications;
pub mod proxy;
pub mod registry;
pub mod scrobbler;
pub mod shortcuts;
pub mod sponsorblock;
pub mod synced_lyrics;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tokio::sync::{Mutex, Notify, mpsc, watch};
use tokio::task::JoinHandle;
use tracing::{info, warn};

use crate::config::ConfigStore;
use crate::ipc::PlayerControlCommand;
use crate::plugins::api_server::{ApiServerConfig, ApiState};
use crate::plugins::auto_pause::{AutoPauseConfig, AutoPauseState, SessionEvent};
use crate::plugins::discord::{DiscordClient, DiscordPluginConfig};
use crate::plugins::downloader::DownloaderConfig;
use crate::plugins::integrations::{LumiaStreamConfig, TunaObsConfig};
use crate::plugins::local_history::{HistoryEntry, HistoryStore, HistoryTracker, LocalHistoryConfig};
use crate::plugins::notifications::{NotificationDispatcher, NotificationsConfig};
use crate::plugins::scrobbler::{LastFmConfig, ScrobbleTracker, ScrobblerClient, ScrobblerConfig};
use crate::plugins::sponsorblock::{MergedSegment, SponsorBlockClient, SponsorBlockConfig};
use crate::plugins::synced_lyrics::{LyricsClient, LyricsResult, SyncedLyricsConfig};
use crate::song_info::{PlayerEvent, SharedPlayerState};

#[derive(Debug, Clone)]
pub enum BackendNotification {
    SponsorBlockSegments {
        video_id: String,
        segments: Vec<MergedSegment>,
    },
    LyricsLoaded(LyricsResult),
    DownloadProgress {
        video_id: String,
        title: String,
        percent: f32,
        status: String,
    },
    DownloadFinished {
        video_id: String,
        ok: bool,
        message: String,
    },
    ApiServerStatus {
        bound_addr: Option<SocketAddr>,
        error: Option<String>,
    },
    ScrobbleStatus {
        ok: bool,
        message: String,
    },
    HistoryData {
        entries: Vec<HistoryEntry>,
        total: usize,
    },
    Toast {
        message: String,
        duration_ms: u32,
    },
    UpdateStatus {
        checking: bool,
        available: Option<crate::updater::UpdateInfo>,
        error: Option<String>,
        manual: bool,
    },
    RestartForUpdate(std::path::PathBuf),
}

/// Central orchestrator for all async backend plugins.
pub struct PluginRuntimeManager {
    pub config_store: ConfigStore,
    pub player: SharedPlayerState,
    pub cmd_tx: mpsc::Sender<PlayerControlCommand>,
    pub notify_tx: mpsc::Sender<BackendNotification>,
    pub http: reqwest::Client,
    pub sponsorblock: SponsorBlockClient,
    pub lyrics: LyricsClient,
    api_task: Mutex<Option<JoinHandle<()>>>,
    loop_task: Mutex<Option<JoinHandle<()>>>,
    shutdown_tx: watch::Sender<bool>,
    config_notify: Arc<Notify>,
    api_bound_addr: Arc<Mutex<Option<SocketAddr>>>,
    window_focused: Arc<AtomicBool>,
    history: Arc<Mutex<HistoryStore>>,
    pending_lastfm_token: Mutex<Option<String>>,
    active_downloads: Mutex<HashMap<String, watch::Sender<bool>>>,
    smoke_mode: bool,
    force_api_server: bool,
}

impl PluginRuntimeManager {
    pub fn new(
        config_store: ConfigStore,
        player: SharedPlayerState,
        cmd_tx: mpsc::Sender<PlayerControlCommand>,
        notify_tx: mpsc::Sender<BackendNotification>,
        smoke_mode: bool,
        force_api_server: bool,
    ) -> Arc<Self> {
        let cfg = config_store.get();
        let proxy_url = if cfg.is_plugin_enabled("auth-proxy-adapter") {
            let p_cfg: proxy::AuthProxyConfig = cfg.plugin_config("auth-proxy-adapter");
            if !p_cfg.proxy.is_empty() {
                Some(p_cfg.proxy)
            } else if !cfg.options.proxy.is_empty() {
                Some(cfg.options.proxy)
            } else {
                None
            }
        } else if !cfg.options.proxy.is_empty() {
            Some(cfg.options.proxy)
        } else {
            None
        };
        let http = proxy::build_http_client(proxy_url.as_deref());
        let sponsorblock = SponsorBlockClient::new(http.clone());
        let lyrics = LyricsClient::new(http.clone());
        let (shutdown_tx, _) = watch::channel(false);

        let history_path = config_store.config_dir().join("history.json");
        let history = Arc::new(Mutex::new(HistoryStore::load(history_path)));

        Arc::new(Self {
            config_store,
            player,
            cmd_tx,
            notify_tx,
            http,
            sponsorblock,
            lyrics,
            api_task: Mutex::new(None),
            loop_task: Mutex::new(None),
            shutdown_tx,
            config_notify: Arc::new(Notify::new()),
            api_bound_addr: Arc::new(Mutex::new(None)),
            window_focused: Arc::new(AtomicBool::new(true)),
            history,
            pending_lastfm_token: Mutex::new(None),
            active_downloads: Mutex::new(HashMap::new()),
            smoke_mode,
            force_api_server,
        })
    }

    pub fn set_window_focused(&self, focused: bool) {
        self.window_focused.store(focused, Ordering::Relaxed);
    }

    pub fn notify_config_changed(&self) {
        self.config_notify.notify_one();
    }

    fn send_notification(&self, notif: BackendNotification) {
        if self.notify_tx.try_send(notif).is_err() {
            warn!("Backend notification channel full or closed");
        }
    }

    pub fn start(self: &Arc<Self>) {
        let mgr = Arc::clone(self);
        let handle = tokio::spawn(async move {
            mgr.reconcile_api_server().await;
            mgr.run_event_loop().await;
        });
        if let Ok(mut guard) = self.loop_task.try_lock() {
            *guard = Some(handle);
        }
    }

    pub async fn shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
        if let Some(handle) = self.loop_task.lock().await.take()
            && tokio::time::timeout(Duration::from_millis(1500), handle)
                .await
                .is_err()
        {
            warn!("Plugin event loop did not exit within shutdown timeout");
        }
        if let Some(api_handle) = self.api_task.lock().await.take() {
            api_handle.abort();
        }
    }

    pub async fn api_addr(&self) -> Option<SocketAddr> {
        *self.api_bound_addr.lock().await
    }

    pub async fn reconcile_api_server(&self) {
        let mut task_guard = self.api_task.lock().await;
        if let Some(handle) = task_guard.take() {
            handle.abort();
        }
        *self.api_bound_addr.lock().await = None;

        let cfg = self.config_store.get();
        let api_cfg: ApiServerConfig = cfg.plugin_config("api-server");
        if !api_cfg.enabled && !self.force_api_server {
            self.send_notification(BackendNotification::ApiServerStatus {
                bound_addr: None,
                error: None,
            });
            return;
        }
        let store = self.config_store.clone();
        let _ = tokio::task::spawn_blocking(move || api_server::ensure_secret(&store)).await;
        let api_cfg: ApiServerConfig = self.config_store.get().plugin_config("api-server");

        let state = ApiState {
            player: self.player.clone(),
            config_store: self.config_store.clone(),
            cmd_tx: self.cmd_tx.clone(),
        };

        match api_server::bind_listener(&api_cfg).await {
            Ok((listener, addr)) => {
                *self.api_bound_addr.lock().await = Some(addr);
                self.send_notification(BackendNotification::ApiServerStatus {
                    bound_addr: Some(addr),
                    error: None,
                });
                let handle = tokio::spawn(async move {
                    if let Err(e) = api_server::serve_with_listener(listener, state).await {
                        warn!("API server stopped: {}", e);
                    }
                });
                *task_guard = Some(handle);
            }
            Err(e) => {
                warn!("Failed to start API server: {}", e);
                self.send_notification(BackendNotification::ApiServerStatus {
                    bound_addr: None,
                    error: Some(e.to_string()),
                });
            }
        }
    }

    pub async fn lookup_sponsorblock(&self, video_id: String) {
        let cfg: SponsorBlockConfig = self.config_store.get().plugin_config("sponsorblock");
        if !cfg.enabled {
            return;
        }
        match self.sponsorblock.fetch_segments(&video_id, &cfg).await {
            Ok(segments) => {
                self.send_notification(BackendNotification::SponsorBlockSegments {
                    video_id,
                    segments,
                });
            }
            Err(e) => {
                warn!("SponsorBlock lookup failed: {}", e);
            }
        }
    }

    pub async fn lookup_lyrics(
        &self,
        video_id: String,
        title: String,
        artist: String,
        album: Option<String>,
        duration: f64,
    ) {
        let cfg: SyncedLyricsConfig = self.config_store.get().plugin_config("synced-lyrics");
        if !cfg.enabled {
            return;
        }
        match self
            .lyrics
            .fetch_lyrics(
                &video_id,
                &title,
                &artist,
                album.as_deref(),
                duration,
                &cfg,
            )
            .await
        {
            Ok(res) => {
                self.send_notification(BackendNotification::LyricsLoaded(res));
            }
            Err(e) => {
                warn!("SyncedLyrics lookup failed: {}", e);
            }
        }
    }

    pub async fn download_song(&self, video_id: String, title: String, artist: String) {
        let cfg: DownloaderConfig = self.config_store.get().plugin_config("downloader");
        if !cfg.enabled {
            return;
        }
        let (cancel_tx, cancel_rx) = watch::channel(false);
        {
            let mut active = self.active_downloads.lock().await;
            if active.contains_key(&video_id) {
                return;
            }
            active.insert(video_id.clone(), cancel_tx);
        }

        let notify_tx = self.notify_tx.clone();
        let vid_prog = video_id.clone();
        let title_prog = title.clone();
        let res = downloader::download_with_yt_dlp_progress(
            &video_id,
            &title,
            &artist,
            &cfg,
            cancel_rx,
            move |percent, status| {
                let _ = notify_tx.try_send(BackendNotification::DownloadProgress {
                    video_id: vid_prog.clone(),
                    title: title_prog.clone(),
                    percent,
                    status: status.to_string(),
                });
            },
        )
        .await;

        self.active_downloads.lock().await.remove(&video_id);
        match res {
            Ok(path) => {
                self.send_notification(BackendNotification::DownloadFinished {
                    video_id,
                    ok: true,
                    message: format!("Downloaded: {}", path.display()),
                });
            }
            Err(e) => {
                self.send_notification(BackendNotification::DownloadFinished {
                    video_id,
                    ok: false,
                    message: e,
                });
            }
        }
    }

    pub async fn cancel_download(&self, video_id: &str) {
        if let Some(tx) = self.active_downloads.lock().await.get(video_id) {
            let _ = tx.send(true);
        }
    }

    pub async fn start_lastfm_auth(&self) {
        let scrob_cfg: ScrobblerConfig = self.config_store.get().plugin_config("scrobbler");
        let lfm: LastFmConfig = scrob_cfg.scrobblers.lastfm;
        let client = ScrobblerClient::new(self.http.clone());
        match client.fetch_lastfm_auth_token(&lfm).await {
            Ok(token) => {
                let url = ScrobblerClient::lastfm_auth_url(&lfm.api_key, &token);
                *self.pending_lastfm_token.lock().await = Some(token);
                if let Err(e) = open::that(&url) {
                    self.send_notification(BackendNotification::Toast {
                        message: format!("Failed to open browser: {e}"),
                        duration_ms: 3500,
                    });
                } else {
                    self.send_notification(BackendNotification::Toast {
                        message: "Approve Pear Desktop in Last.fm, then click Complete Auth".to_string(),
                        duration_ms: 4500,
                    });
                }
            }
            Err(e) => {
                self.send_notification(BackendNotification::ScrobbleStatus {
                    ok: false,
                    message: e.clone(),
                });
                self.send_notification(BackendNotification::Toast {
                    message: e,
                    duration_ms: 3500,
                });
            }
        }
    }

    pub async fn finish_lastfm_auth(&self) -> bool {
        let Some(token) = self.pending_lastfm_token.lock().await.clone() else {
            self.send_notification(BackendNotification::Toast {
                message: "Click Connect Last.fm first".to_string(),
                duration_ms: 3000,
            });
            return false;
        };
        let scrob_cfg: ScrobblerConfig = self.config_store.get().plugin_config("scrobbler");
        let lfm = scrob_cfg.scrobblers.lastfm;
        let client = ScrobblerClient::new(self.http.clone());
        match client.exchange_lastfm_session(&lfm, &token).await {
            Ok(session_key) => {
                *self.pending_lastfm_token.lock().await = None;
                self.config_store.update(|c| {
                    c.merge_plugin_patch(
                        "scrobbler",
                        &serde_json::json!({
                            "scrobblers": {
                                "lastfm": {
                                    "enabled": true,
                                    "sessionKey": session_key
                                }
                            }
                        }),
                    );
                });
                self.send_notification(BackendNotification::ScrobbleStatus {
                    ok: true,
                    message: "Last.fm connected".to_string(),
                });
                self.send_notification(BackendNotification::Toast {
                    message: "Last.fm connected".to_string(),
                    duration_ms: 3000,
                });
                true
            }
            Err(e) => {
                self.send_notification(BackendNotification::ScrobbleStatus {
                    ok: false,
                    message: e.clone(),
                });
                self.send_notification(BackendNotification::Toast {
                    message: e,
                    duration_ms: 3500,
                });
                false
            }
        }
    }

    pub async fn query_history(&self, query: Option<String>, limit: Option<usize>) {
        let store = self.history.lock().await;
        let (entries, total) = store.query(query.as_deref(), limit.unwrap_or(100));
        self.send_notification(BackendNotification::HistoryData { entries, total });
    }

    pub async fn export_history_content(&self, format: &str) -> (&'static str, String) {
        let store = self.history.lock().await;
        match format.to_ascii_lowercase().as_str() {
            "csv" => ("csv", store.export_csv()),
            "m3u" => ("m3u", store.export_m3u()),
            _ => ("json", store.export_json()),
        }
    }

    pub async fn clear_history(&self) {
        let mut store = self.history.lock().await;
        store.clear();
        self.send_notification(BackendNotification::HistoryData {
            entries: Vec::new(),
            total: 0,
        });
    }

    pub async fn check_for_updates(&self, manual: bool) {
        if manual {
            self.send_notification(BackendNotification::UpdateStatus {
                checking: true,
                available: None,
                error: None,
                manual: true,
            });
        }
        match crate::updater::check_latest_release(&self.http, env!("CARGO_PKG_VERSION")).await {
            Ok(Some(info)) => {
                self.send_notification(BackendNotification::UpdateStatus {
                    checking: false,
                    available: Some(info),
                    error: None,
                    manual,
                });
            }
            Ok(None) => {
                self.send_notification(BackendNotification::UpdateStatus {
                    checking: false,
                    available: None,
                    error: None,
                    manual,
                });
                if manual {
                    self.send_notification(BackendNotification::Toast {
                        message: format!("You are on the latest version (v{})", env!("CARGO_PKG_VERSION")),
                        duration_ms: 2800,
                    });
                }
            }
            Err(e) => {
                self.send_notification(BackendNotification::UpdateStatus {
                    checking: false,
                    available: None,
                    error: Some(e.clone()),
                    manual,
                });
                if manual {
                    self.send_notification(BackendNotification::Toast {
                        message: e,
                        duration_ms: 3500,
                    });
                }
            }
        }
    }

    pub async fn install_update(&self, download_url: String) {
        self.send_notification(BackendNotification::Toast {
            message: "Downloading update...".to_string(),
            duration_ms: 10000,
        });
        match crate::updater::download_and_stage_update(&self.http, &download_url).await {
            Ok(exe_path) => {
                self.send_notification(BackendNotification::RestartForUpdate(exe_path));
            }
            Err(e) => {
                self.send_notification(BackendNotification::UpdateStatus {
                    checking: false,
                    available: None,
                    error: Some(e.clone()),
                    manual: true,
                });
                self.send_notification(BackendNotification::Toast {
                    message: format!("Update failed: {e}"),
                    duration_ms: 4000,
                });
            }
        }
    }

    async fn run_event_loop(self: Arc<Self>) {
        let mut rx = self.player.subscribe();
        let mut shutdown_rx = self.shutdown_tx.subscribe();
        let mut discord_client = DiscordClient::new();
        let scrobbler_client = Arc::new(ScrobblerClient::new(self.http.clone()));
        let mut scrobble_tracker = ScrobbleTracker::default();
        let mut history_tracker = HistoryTracker::default();
        let mut notifier = NotificationDispatcher::new();
        let mut ap_state = AutoPauseState::default();
        let mut was_paused = true;

        let (session_tx, mut session_rx) = mpsc::channel::<SessionEvent>(16);
        let _session_guard = if !self.smoke_mode {
            auto_pause::start_windows_session_monitor(session_tx)
        } else {
            None
        };

        let mut paused_since: Option<tokio::time::Instant> = None;
        let mut discord_tick = tokio::time::interval(Duration::from_secs(5));
        discord_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut mic_tick = tokio::time::interval(Duration::from_secs(3));
        mic_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        let mut tuna_failures: u32 = 0;
        let mut tuna_skip_until: Option<tokio::time::Instant> = None;
        let mut lumia_failures: u32 = 0;
        let mut lumia_skip_until: Option<tokio::time::Instant> = None;

        loop {
            let cfg_snap = self.config_store.get();
            let disc_enabled = !self.smoke_mode && cfg_snap.is_plugin_enabled("discord");
            let ap_cfg: AutoPauseConfig = cfg_snap.plugin_config("auto-pause");
            let mic_poll_active = !self.smoke_mode && ap_cfg.enabled && ap_cfg.pause_on_mic_active;

            tokio::select! {
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        if discord_client.is_connected() {
                            let disc_cfg: DiscordPluginConfig = self.config_store.get().plugin_config("discord");
                            let _ = discord_client.send_activity(None, false, 0.0, &disc_cfg).await;
                            discord_client.disconnect();
                        }
                        break;
                    }
                }
                _ = self.config_notify.notified() => {
                    let disc_cfg: DiscordPluginConfig = self.config_store.get().plugin_config("discord");
                    if !disc_cfg.enabled && discord_client.is_connected() {
                        let _ = discord_client.send_activity(None, false, 0.0, &disc_cfg).await;
                        discord_client.disconnect();
                    }
                }
                Some(sev) = session_rx.recv() => {
                    let ap_cfg: AutoPauseConfig = self.config_store.get().plugin_config("auto-pause");
                    let snap = self.player.snapshot().await;
                    let cmd = match sev {
                        SessionEvent::LockedOrSuspended => ap_state.on_session_lock(snap.is_playing, &ap_cfg),
                        SessionEvent::Unlocked => ap_state.on_session_unlock(snap.is_playing, &ap_cfg),
                    };
                    if let Some(c) = cmd {
                        let _ = self.cmd_tx.try_send(c);
                    }
                }
                _ = mic_tick.tick(), if mic_poll_active => {
                    let snap = self.player.snapshot().await;
                    if snap.is_playing || ap_state.paused_by_mic {
                        let ap_cfg: AutoPauseConfig = self.config_store.get().plugin_config("auto-pause");
                        let mic_active = tokio::task::spawn_blocking(auto_pause::is_any_microphone_active)
                            .await
                            .unwrap_or(false);
                        if let Some(c) = ap_state.on_mic_state(mic_active, snap.is_playing, &ap_cfg) {
                            let _ = self.cmd_tx.try_send(c);
                        }
                    }
                }
                evt = rx.recv() => {
                    match evt {
                        Ok(PlayerEvent::VideoChanged { song }) => {
                            let cfg = self.config_store.get();
                            let snap = self.player.snapshot().await;

                            history_tracker.on_track_changed(&song);

                            let notif_cfg: NotificationsConfig = cfg.plugin_config("notifications");
                            let focused = self.window_focused.load(Ordering::Relaxed);
                            if notif_cfg.enabled && !self.smoke_mode && !(notif_cfg.hide_when_focused && focused) {
                                notifier.notify_track(&song, &notif_cfg, &self.http, &self.cmd_tx, false).await;
                            }

                            let scrob_cfg: ScrobblerConfig = cfg.plugin_config("scrobbler");
                            if scrob_cfg.enabled {
                                scrobble_tracker.on_track_changed_with_meta(&song.video_id, &song.title, &song.artist);
                                if scrobble_tracker.mark_now_playing_needed() {
                                    let sc = Arc::clone(&scrobbler_client);
                                    let s = song.clone();
                                    let c = scrob_cfg.clone();
                                    tokio::spawn(async move {
                                        sc.send_now_playing(&s, &c).await;
                                    });
                                }
                            }

                            let disc_cfg: DiscordPluginConfig = cfg.plugin_config("discord");
                            if disc_cfg.enabled && !self.smoke_mode {
                                let _ = discord_client
                                    .send_activity(Some(&song), snap.is_playing, snap.elapsed_seconds, &disc_cfg)
                                    .await;
                            }

                            let tuna_cfg: TunaObsConfig = cfg.plugin_config("tuna-obs");
                            if tuna_cfg.enabled && tuna_skip_until.is_none_or(|t| tokio::time::Instant::now() >= t) {
                                let ok = integrations::push_tuna_obs(&self.http, &tuna_cfg, &song, snap.is_playing, snap.elapsed_seconds).await;
                                update_integration_backoff(ok, &mut tuna_failures, &mut tuna_skip_until);
                            }
                            let lumia_cfg: LumiaStreamConfig = cfg.plugin_config("lumiastream");
                            if lumia_cfg.enabled && lumia_skip_until.is_none_or(|t| tokio::time::Instant::now() >= t) {
                                let ok = integrations::push_lumiastream(&self.http, &lumia_cfg, &song, snap.is_playing).await;
                                update_integration_backoff(ok, &mut lumia_failures, &mut lumia_skip_until);
                            }
                        }
                        Ok(PlayerEvent::PlayerStateChanged { is_playing, position }) => {
                            let transitioned_to_play = is_playing && was_paused;
                            was_paused = !is_playing;
                            if is_playing {
                                paused_since = None;
                                ap_state.on_manual_play();
                            } else if paused_since.is_none() {
                                paused_since = Some(tokio::time::Instant::now());
                            }
                            let cfg = self.config_store.get();
                            let snap = self.player.snapshot().await;
                            if let Some(song) = &snap.current_song {
                                if transitioned_to_play {
                                    let notif_cfg: NotificationsConfig = cfg.plugin_config("notifications");
                                    let focused = self.window_focused.load(Ordering::Relaxed);
                                    if notif_cfg.enabled
                                        && notif_cfg.unpause_notification
                                        && !self.smoke_mode
                                        && !(notif_cfg.hide_when_focused && focused)
                                    {
                                        notifier.notify_track(song, &notif_cfg, &self.http, &self.cmd_tx, true).await;
                                    }
                                }
                                let disc_cfg: DiscordPluginConfig = cfg.plugin_config("discord");
                                if disc_cfg.enabled && !self.smoke_mode {
                                    let _ = discord_client
                                        .send_activity(Some(song), is_playing, position, &disc_cfg)
                                        .await;
                                }
                                let tuna_cfg: TunaObsConfig = cfg.plugin_config("tuna-obs");
                                if tuna_cfg.enabled && tuna_skip_until.is_none_or(|t| tokio::time::Instant::now() >= t) {
                                    let ok = integrations::push_tuna_obs(&self.http, &tuna_cfg, song, is_playing, position).await;
                                    update_integration_backoff(ok, &mut tuna_failures, &mut tuna_skip_until);
                                }
                                let lumia_cfg: LumiaStreamConfig = cfg.plugin_config("lumiastream");
                                if lumia_cfg.enabled && lumia_skip_until.is_none_or(|t| tokio::time::Instant::now() >= t) {
                                    let ok = integrations::push_lumiastream(&self.http, &lumia_cfg, song, is_playing).await;
                                    update_integration_backoff(ok, &mut lumia_failures, &mut lumia_skip_until);
                                }
                            }
                        }
                        Ok(PlayerEvent::PositionChanged { position }) => {
                            let cfg = self.config_store.get();
                            let scrob_cfg: ScrobblerConfig = cfg.plugin_config("scrobbler");
                            let hist_cfg: LocalHistoryConfig = cfg.plugin_config("local-history");
                            if scrob_cfg.enabled || hist_cfg.enabled {
                                let snap = self.player.snapshot().await;
                                if let Some(song) = &snap.current_song {
                                    if scrob_cfg.enabled && scrobble_tracker.on_position(position, song, &scrob_cfg) {
                                        info!("Scrobbling '{}' by '{}'", song.title, song.artist);
                                        let sc = Arc::clone(&scrobbler_client);
                                        let s = song.clone();
                                        let ntx = self.notify_tx.clone();
                                        tokio::spawn(async move {
                                            if let Some((ok, message)) = sc.send_scrobble(&s, &scrob_cfg).await {
                                                let _ = ntx.try_send(BackendNotification::ScrobbleStatus { ok, message });
                                            }
                                        });
                                    }
                                    if hist_cfg.enabled && history_tracker.on_position(position, song, &hist_cfg) {
                                        let entry = HistoryEntry::from_song(song);
                                        let max_entries = hist_cfg.max_entries;
                                        let mut store = self.history.lock().await;
                                        store.record(entry, max_entries);
                                    }
                                }
                            }
                        }
                        Ok(_) => {}
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(_) => break,
                    }
                }
                _ = discord_tick.tick(), if disc_enabled || discord_client.is_connected() => {
                    let cfg = self.config_store.get();
                    let disc_cfg: DiscordPluginConfig = cfg.plugin_config("discord");
                    if !disc_cfg.enabled {
                        if discord_client.is_connected() {
                            let _ = discord_client.send_activity(None, false, 0.0, &disc_cfg).await;
                            discord_client.disconnect();
                        }
                        continue;
                    }
                    if disc_cfg.activity_timeout_enabled
                        && let Some(paused_at) = paused_since
                        && paused_at.elapsed().as_millis() as u64 >= disc_cfg.activity_timeout_time
                    {
                        let _ = discord_client.send_activity(None, false, 0.0, &disc_cfg).await;
                        paused_since = None;
                        continue;
                    }
                    if !discord_client.is_connected()
                        && disc_cfg.auto_reconnect
                        && discord_client.can_attempt_reconnect()
                    {
                        let snap = self.player.snapshot().await;
                        if let Some(song) = &snap.current_song {
                            let _ = discord_client
                                .send_activity(Some(song), snap.is_playing, snap.elapsed_seconds, &disc_cfg)
                                .await;
                        }
                    }
                }
            }
        }
    }
}

fn update_integration_backoff(
    ok: bool,
    failures: &mut u32,
    skip_until: &mut Option<tokio::time::Instant>,
) {
    if ok {
        *failures = 0;
        *skip_until = None;
    } else {
        *failures = failures.saturating_add(1);
        if *failures >= 3 {
            let secs = (5u64 << (*failures - 3).min(4)).min(60);
            *skip_until = Some(tokio::time::Instant::now() + Duration::from_secs(secs));
        }
    }
}
