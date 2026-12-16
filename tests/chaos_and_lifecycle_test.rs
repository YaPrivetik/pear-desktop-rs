use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::http::StatusCode;
use axum::routing::{get, post};
use futures_util::{SinkExt, StreamExt};
use pear_desktop_rs::app::single_instance::{self, InstanceAcquisition};
use pear_desktop_rs::app::window::{is_allowed_in_app_url, is_safe_external_url};
use pear_desktop_rs::config::ConfigStore;
use pear_desktop_rs::ipc::FrontendMessage;
use pear_desktop_rs::plugins::api_server::{self, ApiServerConfig, ApiState, AuthStrategy};
use pear_desktop_rs::plugins::discord::{
    DiscordClient, DiscordPluginConfig, build_set_activity_payload, decode_ipc_frame,
};
use pear_desktop_rs::plugins::downloader::render_filename;
use pear_desktop_rs::plugins::integrations::build_tuna_payload;
use pear_desktop_rs::plugins::notifications::sanitize_toast_fields;
use pear_desktop_rs::plugins::proxy::{build_http_client, parse_wry_proxy};
use pear_desktop_rs::plugins::scrobbler::{ScrobblerClient, ScrobblerConfig, should_scrobble_media};
use pear_desktop_rs::plugins::shortcuts::OsMediaControls;
use pear_desktop_rs::plugins::sponsorblock::{SponsorBlockClient, SponsorBlockConfig};
use pear_desktop_rs::plugins::synced_lyrics::{LyricsClient, SyncedLyricsConfig, parse_lrc};
use pear_desktop_rs::song_info::{MediaType, SharedPlayerState, SongInfo};
use tempfile::TempDir;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

#[test]
fn chaos_config_empty_truncated_corrupt_and_unicode_paths() {
    let tmp = TempDir::new().unwrap();

    // 1. Empty config.json
    let empty_dir = tmp.path().join("empty");
    std::fs::create_dir_all(&empty_dir).unwrap();
    std::fs::write(empty_dir.join("config.json"), "").unwrap();
    let store_empty = ConfigStore::load_from_dir(&empty_dir);
    assert!(store_empty.get().is_plugin_enabled("do-not-track"));
    assert!(empty_dir.join("config.json.corrupt").exists());

    // 2. Truncated JSON
    let trunc_dir = tmp.path().join("truncated");
    std::fs::create_dir_all(&trunc_dir).unwrap();
    std::fs::write(trunc_dir.join("config.json"), "{\"options\": {\"tray\": true").unwrap();
    let store_trunc = ConfigStore::load_from_dir(&trunc_dir);
    assert!(store_trunc.get().is_plugin_enabled("navigation"));
    assert!(trunc_dir.join("config.json.corrupt").exists());

    // 3. Conflicting / wrong-type plugin flags
    let conflict_dir = tmp.path().join("conflict");
    std::fs::create_dir_all(&conflict_dir).unwrap();
    std::fs::write(
        conflict_dir.join("config.json"),
        r#"{"plugins":{"equalizer":{"enabled":"yes","bands":"bad"},"api-server":{"enabled":true,"port":26539},"unknown-plugin":{"enabled":true}}}"#,
    )
    .unwrap();
    let store_conf = ConfigStore::load_from_dir(&conflict_dir);
    let cfg = store_conf.get();
    assert!(!cfg.is_plugin_enabled("equalizer"));
    let eq_cfg: serde_json::Value = cfg.plugin_config("equalizer");
    assert!(eq_cfg.is_object());
    assert!(cfg.is_plugin_enabled("api-server"));

    // 4. Read-only config.json should not panic on update()
    let ro_dir = tmp.path().join("readonly");
    let store_ro = ConfigStore::load_from_dir(&ro_dir);
    let mut perms = std::fs::metadata(store_ro.config_path())
        .unwrap()
        .permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(store_ro.config_path(), perms).unwrap();
    store_ro.update(|c| c.options.always_on_top = true);
    assert!(store_ro.get().options.always_on_top);
    let mut restore_perms = std::fs::metadata(store_ro.config_path())
        .unwrap()
        .permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    restore_perms.set_readonly(false);
    let _ = std::fs::set_permissions(store_ro.config_path(), restore_perms);

    // 5. Cyrillic + space + emoji directory path
    let uni_dir = tmp.path().join("тест конфиг 🎵");
    let store_uni = ConfigStore::load_from_dir(&uni_dir);
    store_uni.update(|c| c.options.tray = true);
    let reloaded = ConfigStore::load_from_dir(&uni_dir);
    assert!(reloaded.get().options.tray);
}

#[test]
fn chaos_ipc_and_extreme_metadata_fuzzing() {
    // Malformed IPC payloads
    for bad in [
        "",
        "{",
        "null",
        r#"{"type":"unknownEvent","payload":123}"#,
        &format!(r#"{{"type":"timeUpdate","elapsed":{}}}"#, "9".repeat(500)),
        r#"{"type":"songInfoUpdate","song":{"title":"\u0000\u202Eevil"}}"#,
    ] {
        let _ = serde_json::from_str::<FrontendMessage>(bad);
    }

    // Untrusted URLs & origins
    assert!(!is_allowed_in_app_url("javascript:alert(1)", true));
    assert!(!is_allowed_in_app_url("file:///C:/Windows/win.ini", true));
    assert!(!is_allowed_in_app_url("https://music.youtube.com.evil.com/", false));
    assert!(!is_safe_external_url("ms-msdt:/id"));

    // Extreme SongInfo values: NaN, Infinity, 1e30, RTL, null bytes, emoji, 10 KiB strings
    let extreme_song = SongInfo {
        title: format!("\0\u{202E}🔥{}", "A".repeat(10_000)),
        artist: format!("\0\r\n🎹{}", "Б".repeat(5_000)),
        album: Some("🎵\0Album".to_string()),
        video_id: "dQw4w9WgXcQ".to_string(),
        song_duration: f64::INFINITY,
        elapsed_seconds: 1e30,
        media_type: MediaType::Audio,
        is_paused: Some(false),
        ..Default::default()
    };

    let (cmd_tx, _cmd_rx) = mpsc::channel(8);
    let mut mc = OsMediaControls::new(None, cmd_tx);
    mc.update_song(&extreme_song);
    mc.update_playback(true, f64::INFINITY);
    mc.update_playback(false, f64::NAN);
    mc.update_playback(true, 1e30);
    mc.detach();

    let disc_payload = build_set_activity_payload(
        Some(&extreme_song),
        true,
        f64::INFINITY,
        &DiscordPluginConfig::default(),
        1,
    );
    assert!(disc_payload["args"]["activity"]["details"].is_string());

    let tuna = build_tuna_payload(&extreme_song, true, f64::NAN);
    assert_eq!(tuna["data"]["progress"], 0);
    assert_eq!(tuna["data"]["duration"], 0);

    let (t_title, t_artist) = sanitize_toast_fields(&extreme_song);
    assert!(!t_title.contains('\0'));
    assert!(!t_artist.contains('\0'));

    let fname = render_filename("{artist} - {title}", &extreme_song.artist, &extreme_song.title);
    assert!(fname.chars().count() <= 181);

    assert!(!should_scrobble_media(&extreme_song, &ScrobblerConfig::default()));

    let lines = parse_lrc("[offset:inf]\n[00:05.00]Hello\n[offset:NaN]\n[00:10.00]World");
    assert_eq!(lines.len(), 2);
    assert!((lines[0].time_secs - 5.0).abs() < 1e-6);
}

#[tokio::test]
async fn chaos_network_failures_429_500_oversized_and_discord() {
    let lyr_hits = Arc::new(AtomicUsize::new(0));
    let lfm_hits = Arc::new(AtomicUsize::new(0));

    let app = Router::new()
        .route("/sb-429/api/skipSegments", get(|| async { StatusCode::TOO_MANY_REQUESTS }))
        .route("/sb-bad/api/skipSegments", get(|| async { "{not valid json" }))
        .route(
            "/sb-huge/api/skipSegments",
            get(|| async { "x".repeat(3 * 1024 * 1024) }),
        )
        .route(
            "/sb-slow/api/skipSegments",
            get(|| async {
                tokio::time::sleep(Duration::from_secs(3)).await;
                "[]"
            }),
        )
        .route(
            "/lyr-flaky/api/get",
            get({
                let hits = Arc::clone(&lyr_hits);
                move || {
                    let hits = Arc::clone(&hits);
                    async move {
                        let n = hits.fetch_add(1, Ordering::SeqCst);
                        if n == 0 {
                            (StatusCode::SERVICE_UNAVAILABLE, "retry later".to_string())
                        } else {
                            (
                                StatusCode::OK,
                                r#"{"syncedLyrics":"[00:01.00]Recovered","plainLyrics":"Recovered"}"#.to_string(),
                            )
                        }
                    }
                }
            }),
        )
        .route("/lyr-bad/api/get", get(|| async { "{broken" }))
        .route(
            "/lastfm-err200",
            post(|| async { r#"{"error":9,"message":"Invalid session key"}"# }),
        )
        .route(
            "/lastfm-500-then-ok",
            post({
                let hits = Arc::clone(&lfm_hits);
                move || {
                    let hits = Arc::clone(&hits);
                    async move {
                        let n = hits.fetch_add(1, Ordering::SeqCst);
                        if n == 0 {
                            (StatusCode::INTERNAL_SERVER_ERROR, "oops")
                        } else {
                            (StatusCode::OK, r#"{"scrobbles":{}}"#)
                        }
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base = format!("http://{addr}");

    // Broken proxy URLs must not panic and must yield a working direct client
    assert!(parse_wry_proxy(":::not-a-proxy").is_none());
    assert!(parse_wry_proxy("ftp://127.0.0.1:21").is_none());
    let fallback_http = build_http_client(Some("://bad proxy url"));

    // SponsorBlock chaos
    let sb = SponsorBlockClient::new(fallback_http.clone());
    for suffix in ["sb-429", "sb-bad", "sb-huge"] {
        let cfg = SponsorBlockConfig {
            enabled: true,
            api_url: format!("{base}/{suffix}"),
            ..Default::default()
        };
        assert!(sb.fetch_segments("dQw4w9WgXcQ", &cfg).await.is_err());
    }
    let short_http = reqwest::Client::builder()
        .timeout(Duration::from_millis(300))
        .build()
        .unwrap();
    let sb_slow = SponsorBlockClient::new(short_http);
    let slow_cfg = SponsorBlockConfig {
        enabled: true,
        api_url: format!("{base}/sb-slow"),
        ..Default::default()
    };
    assert!(sb_slow.fetch_segments("dQw4w9WgXcQ", &slow_cfg).await.is_err());

    // LRCLIB: 503 must NOT be cached; subsequent call succeeds
    let lyr = LyricsClient::new(fallback_http.clone());
    let lyr_cfg = SyncedLyricsConfig {
        enabled: true,
        show_lyrics_even_if_inexact: false,
        api_url: format!("{base}/lyr-flaky"),
        ..Default::default()
    };
    assert!(
        lyr.fetch_lyrics("v1", "Song", "Artist", None, 120.0, &lyr_cfg)
            .await
            .is_err()
    );
    let recovered = lyr
        .fetch_lyrics("v1", "Song", "Artist", None, 120.0, &lyr_cfg)
        .await
        .unwrap();
    assert!(recovered.synced);
    assert_eq!(recovered.lines[0].text, "Recovered");

    let lyr_bad_cfg = SyncedLyricsConfig {
        enabled: true,
        show_lyrics_even_if_inexact: false,
        api_url: format!("{base}/lyr-bad"),
        ..Default::default()
    };
    assert!(
        lyr.fetch_lyrics("v2", "Bad", "Artist", None, 120.0, &lyr_bad_cfg)
            .await
            .is_err()
    );

    // Last.fm: API error in HTTP 200 & 500 retry
    let scrob = ScrobblerClient::new(fallback_http);
    let song = SongInfo {
        title: "Track".into(),
        artist: "Artist".into(),
        video_id: "vid".into(),
        song_duration: 180.0,
        media_type: MediaType::Audio,
        ..Default::default()
    };
    let mut sc_cfg = ScrobblerConfig {
        enabled: true,
        ..Default::default()
    };
    sc_cfg.scrobblers.lastfm.enabled = true;
    sc_cfg.scrobblers.lastfm.api_key = "k".into();
    sc_cfg.scrobblers.lastfm.secret = "s".into();
    sc_cfg.scrobblers.lastfm.session_key = Some("sk".into());
    sc_cfg.scrobblers.lastfm.api_root = format!("{base}/lastfm-err200");
    scrob.send_scrobble(&song, &sc_cfg).await;

    sc_cfg.scrobblers.lastfm.api_root = format!("{base}/lastfm-500-then-ok");
    scrob.send_scrobble(&song, &sc_cfg).await;
    assert_eq!(lfm_hits.load(Ordering::SeqCst), 2);

    // Discord malformed frame decode & missing pipe
    let mut bogus_frame = Vec::new();
    bogus_frame.extend_from_slice(&1u32.to_le_bytes());
    bogus_frame.extend_from_slice(&u32::MAX.to_le_bytes());
    bogus_frame.extend_from_slice(b"{}");
    assert!(decode_ipc_frame(&bogus_frame).is_none());

    let mut disc = DiscordClient::new();
    if !disc.is_connected() {
        let _ = tokio::time::timeout(Duration::from_secs(3), disc.connect()).await;
    }
}

#[tokio::test]
async fn chaos_concurrency_api_spam_and_single_instance_unicode_url() {
    // 1. Single instance with spaces/Cyrillic dir & Unicode URL forwarding
    let tmp = TempDir::new().unwrap();
    let si_dir = tmp.path().join("профиль с пробелами 🎵");
    std::fs::create_dir_all(&si_dir).unwrap();

    let (wake_tx, mut wake_rx) = mpsc::channel::<Option<String>>(8);
    let guard = match single_instance::acquire_or_forward(&si_dir, None, move |u| {
        let _ = wake_tx.try_send(u);
    }) {
        InstanceAcquisition::Primary(g) => g,
        InstanceAcquisition::SecondaryForwarded => panic!("expected primary acquisition"),
    };

    let long_unicode_url = format!(
        "https://music.youtube.com/watch?v=dQw4w9WgXcQ&list=RD&note={}",
        "привет_мир_🎵_".repeat(40)
    );
    let si_dir_2 = si_dir.clone();
    let expected_url = long_unicode_url.clone();
    let forwarded = tokio::task::spawn_blocking(move || {
        matches!(
            single_instance::acquire_or_forward(&si_dir_2, Some(&expected_url), |_| {}),
            InstanceAcquisition::SecondaryForwarded
        )
    })
    .await
    .unwrap();
    assert!(forwarded);

    let received = tokio::time::timeout(Duration::from_secs(2), wake_rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(received.as_deref(), Some(long_unicode_url.as_str()));

    drop(guard);
    assert!(!si_dir.join("instance.port").exists());

    // Re-acquire after clean Drop
    let guard2 = single_instance::acquire_or_forward(&si_dir, None, |_| {});
    assert!(matches!(guard2, InstanceAcquisition::Primary(_)));
    drop(guard2);

    // 2. Concurrent API spam + plugin toggles + oversized WS frame rejection
    let api_dir = tmp.path().join("api-chaos");
    let store = ConfigStore::load_from_dir(&api_dir);
    let api_cfg = ApiServerConfig {
        enabled: true,
        hostname: "127.0.0.1".into(),
        port: 0,
        auth_strategy: AuthStrategy::None,
        secret: "chaos-secret".into(),
        authorized_clients: vec![],
    };
    store.update(|c| c.set_plugin_config("api-server", &api_cfg));

    let player = SharedPlayerState::new();
    let (cmd_tx, mut cmd_rx) = mpsc::channel(256);
    tokio::spawn(async move {
        while cmd_rx.recv().await.is_some() {}
    });
    let state = ApiState {
        player: player.clone(),
        config_store: store.clone(),
        cmd_tx,
    };
    let (listener, addr) = api_server::bind_listener(&api_cfg).await.unwrap();
    tokio::spawn(async move {
        let _ = api_server::serve_with_listener(listener, state).await;
    });

    let http = reqwest::Client::new();
    let base = format!("http://{addr}");

    let mut handles = Vec::new();
    for i in 0..8 {
        let h = http.clone();
        let b = base.clone();
        let st = store.clone();
        handles.push(tokio::spawn(async move {
            for j in 0..20 {
                let r = h.post(format!("{b}/api/v1/next")).send().await.unwrap();
                assert!(r.status().is_success() || r.status() == StatusCode::TOO_MANY_REQUESTS);
                if j % 5 == 0 {
                    st.update(|c| c.set_plugin_enabled("equalizer", (i + j) % 2 == 0));
                }
            }
        }));
    }
    for h in handles {
        h.await.unwrap();
    }

    // Oversized (>64 KiB) WebSocket frame must be rejected cleanly without crashing server
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/v1/ws"))
        .await
        .unwrap();
    let _ = tokio::time::timeout(Duration::from_secs(2), ws.next()).await;
    let oversized = "x".repeat(80 * 1024);
    let _ = ws.send(Message::Text(oversized.into())).await;
    // Health endpoint still responds 200 OK
    let health = http.get(format!("{base}/api/v1/health")).send().await.unwrap();
    assert_eq!(health.status(), StatusCode::OK);
}

#[tokio::test]
async fn soak_player_state_and_api_burst() {
    let tmp = TempDir::new().unwrap();
    let store = ConfigStore::load_from_dir(tmp.path());
    let api_cfg = ApiServerConfig {
        enabled: true,
        hostname: "127.0.0.1".into(),
        port: 0,
        auth_strategy: AuthStrategy::None,
        secret: "soak-secret".into(),
        authorized_clients: vec![],
    };
    let player = SharedPlayerState::new();
    let (cmd_tx, mut cmd_rx) = mpsc::channel(256);
    tokio::spawn(async move {
        while cmd_rx.recv().await.is_some() {}
    });
    let state = ApiState {
        player: player.clone(),
        config_store: store.clone(),
        cmd_tx,
    };
    let (listener, addr) = api_server::bind_listener(&api_cfg).await.unwrap();
    tokio::spawn(async move {
        let _ = api_server::serve_with_listener(listener, state).await;
    });

    let http = reqwest::Client::new();
    let health_url = format!("http://{addr}/api/v1/health");

    for i in 0..2000u32 {
        if i % 50 == 0 {
            let _ = player
                .update_song(SongInfo {
                    title: format!("Soak Track {i}"),
                    artist: "Soak Artist".into(),
                    video_id: format!("vid_{i}"),
                    song_duration: 180.0,
                    is_paused: Some(false),
                    ..Default::default()
                })
                .await;
        } else {
            player.update_position((i % 180) as f64).await;
        }
        if i % 100 == 0 {
            let resp = http.get(&health_url).send().await.unwrap();
            assert_eq!(resp.status(), StatusCode::OK);
        }
    }
    let snap = player.snapshot().await;
    assert!(snap.current_song.is_some());
}
