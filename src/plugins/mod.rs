pub mod api_server;
pub mod discord;
pub mod do_not_track;
pub mod downloader;
pub mod integrations;
pub mod notifications;
pub mod proxy;
pub mod registry;
pub mod scrobbler;
pub mod shortcuts;
pub mod sponsorblock;
pub mod synced_lyrics;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{Mutex, Notify, mpsc, watch};
use tokio::task::JoinHandle;
use tracing::{info, warn};

use crate::config::ConfigStore;
use crate::ipc::PlayerControlCommand;
use crate::plugins::api_server::{ApiServerConfig, ApiState};
use crate::plugins::discord::{DiscordClient, DiscordPluginConfig};
use crate::plugins::downloader::DownloaderConfig;
use crate::plugins::integrations::{LumiaStreamConfig, TunaObsConfig};
use crate::plugins::notifications::{NotificationDispatcher, NotificationsConfig};
use crate::plugins::scrobbler::{ScrobbleTracker, ScrobblerClient, ScrobblerConfig};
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
    DownloadFinished {
        ok: bool,
        message: String,
    },
    ApiServerBound(Option<SocketAddr>),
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
            smoke_mode,
            force_api_server,
        })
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
            self.send_notification(BackendNotification::ApiServerBound(None));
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
                self.send_notification(BackendNotification::ApiServerBound(Some(addr)));
                let handle = tokio::spawn(async move {
                    if let Err(e) = api_server::serve_with_listener(listener, state).await {
                        warn!("API server stopped: {}", e);
                    }
                });
                *task_guard = Some(handle);
            }
            Err(e) => {
                warn!("Failed to start API server: {}", e);
                self.send_notification(BackendNotification::ApiServerBound(None));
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
        match downloader::download_with_yt_dlp(&video_id, &title, &artist, &cfg).await {
            Ok(path) => {
                self.send_notification(BackendNotification::DownloadFinished {
                    ok: true,
                    message: format!("Downloaded: {}", path.display()),
                });
            }
            Err(e) => {
                self.send_notification(BackendNotification::DownloadFinished {
                    ok: false,
                    message: e,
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
        let mut notifier = NotificationDispatcher::new();

        let mut paused_since: Option<tokio::time::Instant> = None;
        let mut discord_tick = tokio::time::interval(Duration::from_secs(5));
        discord_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        let mut tuna_failures: u32 = 0;
        let mut tuna_skip_until: Option<tokio::time::Instant> = None;
        let mut lumia_failures: u32 = 0;
        let mut lumia_skip_until: Option<tokio::time::Instant> = None;

        loop {
            let disc_enabled =
                !self.smoke_mode && self.config_store.get().is_plugin_enabled("discord");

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
                evt = rx.recv() => {
                    match evt {
                        Ok(PlayerEvent::VideoChanged { song }) => {
                            let cfg = self.config_store.get();
                            let snap = self.player.snapshot().await;

                            let notif_cfg: NotificationsConfig = cfg.plugin_config("notifications");
                            if notif_cfg.enabled && !self.smoke_mode {
                                notifier.notify_track(&song).await;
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
                            if is_playing {
                                paused_since = None;
                            } else if paused_since.is_none() {
                                paused_since = Some(tokio::time::Instant::now());
                            }
                            let cfg = self.config_store.get();
                            let snap = self.player.snapshot().await;
                            if let Some(song) = &snap.current_song {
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
                            if scrob_cfg.enabled {
                                let snap = self.player.snapshot().await;
                                if let Some(song) = &snap.current_song
                                    && scrobble_tracker.on_position(position, song, &scrob_cfg)
                                {
                                    info!("Scrobbling '{}' by '{}'", song.title, song.artist);
                                    let sc = Arc::clone(&scrobbler_client);
                                    let s = song.clone();
                                    tokio::spawn(async move {
                                        sc.send_scrobble(&s, &scrob_cfg).await;
                                    });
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
