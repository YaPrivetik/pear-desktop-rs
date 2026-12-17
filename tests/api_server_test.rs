use std::time::Duration;

use axum::http::StatusCode;
use futures_util::{SinkExt, StreamExt};
use pear_desktop_rs::config::ConfigStore;
use pear_desktop_rs::ipc::PlayerControlCommand;
use pear_desktop_rs::plugins::api_server::{
    self, ApiServerConfig, ApiState, AuthStrategy,
};
use pear_desktop_rs::song_info::{MediaType, SharedPlayerState, SongInfo};
use tempfile::TempDir;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

async fn spawn_test_api(auth_strategy: AuthStrategy) -> (std::net::SocketAddr, SharedPlayerState, mpsc::Receiver<PlayerControlCommand>, TempDir) {
    let tmp = TempDir::new().unwrap();
    let config_store = ConfigStore::load_from_dir(tmp.path());
    let api_cfg = ApiServerConfig {
        enabled: true,
        hostname: "127.0.0.1".into(),
        port: 0,
        auth_strategy,
        secret: "integration-test-secret".into(),
        authorized_clients: vec![],
    };
    config_store.update(|c| c.set_plugin_config("api-server", &api_cfg));

    let player = SharedPlayerState::new();
    let (cmd_tx, cmd_rx) = mpsc::channel(256);
    let state = ApiState {
        player: player.clone(),
        config_store,
        cmd_tx,
    };

    let (listener, addr) = api_server::bind_listener(&api_cfg).await.unwrap();
    tokio::spawn(async move {
        let _ = api_server::serve_with_listener(listener, state).await;
    });

    (addr, player, cmd_rx, tmp)
}

#[tokio::test]
async fn api_server_rest_and_websocket_end_to_end() {
    let (addr, player, mut cmd_rx, _tmp) = spawn_test_api(AuthStrategy::None).await;
    let base = format!("http://{addr}");
    let client = reqwest::Client::new();

    // Health check
    let health = client.get(format!("{base}/api/v1/health")).send().await.unwrap();
    assert_eq!(health.status(), StatusCode::OK);
    let health_json: serde_json::Value = health.json().await.unwrap();
    assert_eq!(health_json["status"], "ok");

    // Initially no song
    let empty_song = client.get(format!("{base}/api/v1/song")).send().await.unwrap();
    assert_eq!(empty_song.status(), StatusCode::NO_CONTENT);

    // Update player song and query
    player
        .update_song(SongInfo {
            title: "Resonance".into(),
            artist: "HOME".into(),
            video_id: "8GW6sLrK40k".into(),
            song_duration: 212.0,
            media_type: MediaType::Audio,
            is_paused: Some(false),
            ..Default::default()
        })
        .await;

    let song_resp = client.get(format!("{base}/api/v1/song")).send().await.unwrap();
    assert_eq!(song_resp.status(), StatusCode::OK);
    let song_json: serde_json::Value = song_resp.json().await.unwrap();
    assert_eq!(song_json["title"], "Resonance");
    assert_eq!(song_json["artist"], "HOME");
    assert!(song_json["elapsedMilliseconds"].is_u64());

    // Play playlist endpoint (valid + invalid)
    assert_eq!(
        client
            .post(format!("{base}/api/v1/play-playlist"))
            .json(&serde_json::json!({ "playlistId": "PL_test123" }))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        cmd_rx.recv().await.unwrap(),
        PlayerControlCommand::PlayPlaylist("PL_test123".into())
    );
    assert_eq!(
        client
            .post(format!("{base}/api/v1/play-playlist"))
            .json(&serde_json::json!({ "playlistId": "../bad" }))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );

    // Control commands
    assert_eq!(
        client.post(format!("{base}/api/v1/next")).send().await.unwrap().status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(cmd_rx.recv().await.unwrap(), PlayerControlCommand::Next);

    assert_eq!(
        client
            .post(format!("{base}/api/v1/volume"))
            .json(&serde_json::json!({ "volume": 65 }))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        cmd_rx.recv().await.unwrap(),
        PlayerControlCommand::SetVolume(65)
    );

    assert_eq!(
        client
            .post(format!("{base}/api/v1/seek-to"))
            .json(&serde_json::json!({ "seconds": 45.0 }))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        cmd_rx.recv().await.unwrap(),
        PlayerControlCommand::SeekTo(45.0)
    );

    // WebSocket stream & bidirectional command
    let ws_url = format!("ws://{addr}/api/v1/ws");
    let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
    let first = tokio::time::timeout(Duration::from_secs(2), ws.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let first_txt = first.into_text().unwrap();
    let first_json: serde_json::Value = serde_json::from_str(&first_txt).unwrap();
    assert_eq!(first_json["type"], "PLAYER_INFO");
    assert_eq!(first_json["song"]["title"], "Resonance");

    // Broadcast a new song -> WebSocket receives VIDEO_CHANGED
    player
        .update_song(SongInfo {
            title: "Nightcall".into(),
            artist: "Kavinsky".into(),
            video_id: "MV_3Dpw-BRY".into(),
            song_duration: 258.0,
            ..Default::default()
        })
        .await;

    let second = tokio::time::timeout(Duration::from_secs(2), ws.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let second_json: serde_json::Value = serde_json::from_str(&second.into_text().unwrap()).unwrap();
    assert_eq!(second_json["type"], "VIDEO_CHANGED");
    assert_eq!(second_json["song"]["title"], "Nightcall");

    // Send control command via WebSocket
    ws.send(Message::Text(r#"{"action":"previous"}"#.into()))
        .await
        .unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), cmd_rx.recv())
            .await
            .unwrap()
            .unwrap(),
        PlayerControlCommand::Previous
    );
}

#[tokio::test]
async fn api_server_auth_at_first_enforces_bearer_token() {
    let (addr, _player, _cmd_rx, _tmp) = spawn_test_api(AuthStrategy::AuthAtFirst).await;
    let base = format!("http://{addr}");
    let client = reqwest::Client::new();

    let unauth = client.get(format!("{base}/api/v1/plugins")).send().await.unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    let auth_resp = client
        .post(format!("{base}/auth/my-remote"))
        .send()
        .await
        .unwrap();
    assert_eq!(auth_resp.status(), StatusCode::OK);
    let auth_json: serde_json::Value = auth_resp.json().await.unwrap();
    let token = auth_json["accessToken"].as_str().unwrap().to_string();
    assert_eq!(token.len(), 64);

    let bad = client
        .get(format!("{base}/api/v1/plugins"))
        .bearer_auth("wrong-token")
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), StatusCode::UNAUTHORIZED);

    let ok = client
        .get(format!("{base}/api/v1/plugins"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(ok.status(), StatusCode::OK);
    let list: Vec<serde_json::Value> = ok.json().await.unwrap();
    assert!(list.len() >= 35);

    // Browser cross-origin requests to /auth/{id} must be rejected
    let cross_origin_auth = client
        .post(format!("{base}/auth/evil-site"))
        .header("Origin", "https://evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(cross_origin_auth.status(), StatusCode::FORBIDDEN);

    // Client registration cap (64 clients max)
    for i in 1..64 {
        let resp = client
            .post(format!("{base}/auth/client-{i}"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }
    let overflow = client
        .post(format!("{base}/auth/client-overflow"))
        .send()
        .await
        .unwrap();
    assert_eq!(overflow.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn api_server_websocket_filters_internal_commands_and_checks_origin_when_unauthenticated() {
    let (addr, _player, mut cmd_rx, _tmp) = spawn_test_api(AuthStrategy::None).await;

    // WebSocket from a third-party browser origin is rejected when AuthStrategy::None
    let ws_req = tokio_tungstenite::tungstenite::http::Request::builder()
        .uri(format!("ws://{addr}/api/v1/ws"))
        .header("Host", addr.to_string())
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Version", "13")
        .header("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ==")
        .header("Origin", "https://evil.example")
        .body(())
        .unwrap();
    let err = tokio_tungstenite::connect_async(ws_req).await;
    assert!(err.is_err());

    // Connected client cannot trigger internal commands like openSettings/navigate
    let ws_url = format!("ws://{addr}/api/v1/ws");
    let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
    let _ = ws.next().await;

    ws.send(Message::Text(r#"{"action":"openSettings"}"#.into()))
        .await
        .unwrap();
    ws.send(Message::Text(r#"{"action":"navigate","payload":"https://evil.example"}"#.into()))
        .await
        .unwrap();
    ws.send(Message::Text(r#"{"action":"togglePlay"}"#.into()))
        .await
        .unwrap();

    let received = tokio::time::timeout(Duration::from_secs(2), cmd_rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(received, PlayerControlCommand::TogglePlay);
}
