use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use tower_http::cors::{Any, CorsLayer};
use tracing::{info, warn};

use crate::config::ConfigStore;
use crate::ipc::PlayerControlCommand;
use crate::plugins::registry;
use crate::song_info::{RepeatMode, SharedPlayerState};

pub const API_VERSION: &str = "v1";
pub const LEGACY_DEFAULT_SECRET: &str = "pear-desktop-rs-secret";
pub const MAX_AUTHORIZED_CLIENTS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AuthStrategy {
    #[default]
    AuthAtFirst,
    None,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct ApiServerConfig {
    pub enabled: bool,
    pub hostname: String,
    pub port: u16,
    pub auth_strategy: AuthStrategy,
    pub secret: String,
    pub authorized_clients: Vec<String>,
}

impl Default for ApiServerConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            hostname: "127.0.0.1".to_string(),
            port: 26538,
            auth_strategy: AuthStrategy::AuthAtFirst,
            secret: String::new(),
            authorized_clients: Vec::new(),
        }
    }
}

fn generate_random_secret_hex() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    use std::time::{SystemTime, UNIX_EPOCH};

    let mut hasher = Sha256::new();
    for _ in 0..4 {
        let rs = RandomState::new();
        hasher.update(rs.build_hasher().finish().to_le_bytes());
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    hasher.update(nanos.to_le_bytes());
    hasher.update(std::process::id().to_le_bytes());
    let stack_marker = 0u8;
    hasher.update((&stack_marker as *const u8 as usize).to_le_bytes());

    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

pub fn ensure_secret(config_store: &ConfigStore) -> String {
    let cur: ApiServerConfig = config_store.get().plugin_config("api-server");
    if !cur.secret.trim().is_empty() && cur.secret != LEGACY_DEFAULT_SECRET {
        return cur.secret;
    }
    config_store.update(|cfg| {
        let mut api_cfg: ApiServerConfig = cfg.plugin_config("api-server");
        if api_cfg.secret.trim().is_empty() || api_cfg.secret == LEGACY_DEFAULT_SECRET {
            api_cfg.secret = generate_random_secret_hex();
            cfg.set_plugin_config("api-server", &api_cfg);
        }
        api_cfg.secret
    })
}

fn reject_browser_origin(headers: &HeaderMap) -> Result<(), StatusCode> {
    let Some(origin) = headers.get(axum::http::header::ORIGIN) else {
        return Ok(());
    };
    let Ok(raw) = origin.to_str() else {
        return Err(StatusCode::FORBIDDEN);
    };
    if raw.eq_ignore_ascii_case("https://music.youtube.com") {
        Ok(())
    } else {
        Err(StatusCode::FORBIDDEN)
    }
}

pub fn is_allowed_remote_command(cmd: &PlayerControlCommand) -> bool {
    !matches!(
        cmd,
        PlayerControlCommand::Navigate(_)
            | PlayerControlCommand::Reload
            | PlayerControlCommand::ForceReload
            | PlayerControlCommand::OpenSettings
            | PlayerControlCommand::SyncConfig
            | PlayerControlCommand::InjectThemes
            | PlayerControlCommand::RunSmokeCheck
    )
}

#[derive(Clone)]
pub struct ApiState {
    pub player: SharedPlayerState,
    pub config_store: ConfigStore,
    pub cmd_tx: mpsc::Sender<PlayerControlCommand>,
}

/// Computes RFC 2104 HMAC-SHA256 hex digest for API bearer tokens.
pub fn hmac_sha256_hex(secret: &str, message: &str) -> String {
    const BLOCK_SIZE: usize = 64;
    let mut key_bytes = [0u8; BLOCK_SIZE];
    let raw = secret.as_bytes();
    if raw.len() > BLOCK_SIZE {
        let hashed = Sha256::digest(raw);
        key_bytes[..32].copy_from_slice(&hashed);
    } else {
        key_bytes[..raw.len()].copy_from_slice(raw);
    }

    let mut ipad = [0x36u8; BLOCK_SIZE];
    let mut opad = [0x5cu8; BLOCK_SIZE];
    for i in 0..BLOCK_SIZE {
        ipad[i] ^= key_bytes[i];
        opad[i] ^= key_bytes[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(message.as_bytes());
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    let result = outer.finalize();

    let mut hex = String::with_capacity(64);
    for byte in result {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

pub fn issue_token(secret: &str, client_id: &str) -> String {
    hmac_sha256_hex(secret, client_id)
}

fn check_auth(headers: &HeaderMap, state: &ApiState) -> Result<(), StatusCode> {
    let cfg: ApiServerConfig = state.config_store.get().plugin_config("api-server");
    if cfg.auth_strategy == AuthStrategy::None {
        return Ok(());
    }
    let Some(auth) = headers.get(axum::http::header::AUTHORIZATION) else {
        return Err(StatusCode::UNAUTHORIZED);
    };
    let Ok(raw) = auth.to_str() else {
        return Err(StatusCode::UNAUTHORIZED);
    };
    let token = raw
        .strip_prefix("Bearer ")
        .or_else(|| raw.strip_prefix("bearer "))
        .unwrap_or(raw)
        .trim();

    if cfg
        .authorized_clients
        .iter()
        .any(|client| constant_time_eq(&issue_token(&cfg.secret, client), token))
    {
        Ok(())
    } else {
        Err(StatusCode::UNAUTHORIZED)
    }
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.bytes().zip(b.bytes()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AuthResponse {
    access_token: String,
}

#[derive(Debug, Deserialize)]
struct VolumePayload {
    volume: u8,
}

#[derive(Debug, Deserialize)]
struct SeekPayload {
    seconds: f64,
}

#[derive(Debug, Deserialize)]
struct RepeatPayload {
    iteration: Option<usize>,
    mode: Option<RepeatMode>,
}

#[derive(Debug, Deserialize)]
struct FullscreenPayload {
    state: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddQueuePayload {
    video_id: String,
    #[serde(default)]
    insert_position: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PlayIndexPayload {
    index: usize,
}

#[derive(Debug, Deserialize)]
struct SearchPayload {
    query: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlayPlaylistPayload {
    playlist_id: String,
}

pub fn build_router(state: ApiState) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);
    let ws_permits = Arc::new(tokio::sync::Semaphore::new(32));

    Router::new()
        .route("/api/v1/health", get(health_handler))
        .route("/auth/{id}", post(auth_client_handler))
        .route("/api/v1/song", get(get_song_handler))
        .route("/api/v1/queue", get(get_queue_handler).post(add_queue_handler))
        .route("/api/v1/queue/{index}", delete(delete_queue_handler))
        .route("/api/v1/volume", get(get_volume_handler).post(set_volume_handler))
        .route("/api/v1/repeat-mode", get(get_repeat_handler))
        .route("/api/v1/shuffle", get(get_shuffle_handler).post(shuffle_handler))
        .route("/api/v1/like-state", get(get_like_state_handler))
        .route("/api/v1/plugins", get(get_plugins_handler))
        .route("/api/v1/previous", post(previous_handler))
        .route("/api/v1/next", post(next_handler))
        .route("/api/v1/play-playlist", post(play_playlist_handler))
        .route("/api/v1/play", post(play_handler))
        .route("/api/v1/pause", post(pause_handler))
        .route("/api/v1/toggle-play", post(toggle_play_handler))
        .route("/api/v1/like", post(like_handler))
        .route("/api/v1/dislike", post(dislike_handler))
        .route("/api/v1/toggle-mute", post(toggle_mute_handler))
        .route("/api/v1/seek-to", post(seek_to_handler))
        .route("/api/v1/switch-repeat", post(switch_repeat_handler))
        .route("/api/v1/go-back", post(go_back_handler))
        .route("/api/v1/go-forward", post(go_forward_handler))
        .route("/api/v1/fullscreen", post(fullscreen_handler))
        .route("/api/v1/play-index", post(play_index_handler))
        .route("/api/v1/search", post(search_handler))
        .route("/api/v1/ws", get(ws_handler))
        .layer(axum::Extension(ws_permits))
        .layer(cors)
        .with_state(Arc::new(state))
}

pub async fn bind_listener(cfg: &ApiServerConfig) -> std::io::Result<(tokio::net::TcpListener, SocketAddr)> {
    let addr = format!("{}:{}", cfg.hostname, cfg.port);
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    let local = listener.local_addr()?;
    info!("API server listening on http://{}", local);
    Ok((listener, local))
}

pub async fn serve_with_listener(
    listener: tokio::net::TcpListener,
    state: ApiState,
) -> std::io::Result<()> {
    let app = build_router(state);
    axum::serve(listener, app).await
}

async fn health_handler(State(state): State<Arc<ApiState>>) -> impl IntoResponse {
    let snap = state.player.snapshot().await;
    Json(serde_json::json!({
        "status": "ok",
        "apiVersion": API_VERSION,
        "playing": snap.is_playing,
        "hasSong": snap.current_song.is_some(),
    }))
}

async fn auth_client_handler(
    headers: HeaderMap,
    Path(id): Path<String>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<AuthResponse>, StatusCode> {
    reject_browser_origin(&headers)?;
    let trimmed = id.trim().to_string();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let store = state.config_store.clone();
    let token_res = tokio::task::spawn_blocking(move || {
        let secret = ensure_secret(&store);
        store.update(|cfg| {
            let mut api_cfg: ApiServerConfig = cfg.plugin_config("api-server");
            if api_cfg.secret.trim().is_empty() || api_cfg.secret == LEGACY_DEFAULT_SECRET {
                api_cfg.secret = secret.clone();
            }
            if !api_cfg.authorized_clients.contains(&trimmed) {
                if api_cfg.authorized_clients.len() >= MAX_AUTHORIZED_CLIENTS {
                    return Err(StatusCode::TOO_MANY_REQUESTS);
                }
                api_cfg.authorized_clients.push(trimmed.clone());
                cfg.set_plugin_config("api-server", &api_cfg);
            }
            Ok(issue_token(&api_cfg.secret, &trimmed))
        })
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)??;
    Ok(Json(AuthResponse {
        access_token: token_res,
    }))
}

async fn get_song_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
) -> Result<impl IntoResponse, StatusCode> {
    check_auth(&headers, &state)?;
    let snap = state.player.snapshot().await;
    match snap.current_song {
        Some(song) => {
            let mut val = serde_json::to_value(&song).unwrap_or_else(|_| serde_json::json!({}));
            if let Some(obj) = val.as_object_mut() {
                let elapsed_ms = if snap.elapsed_seconds.is_finite() && snap.elapsed_seconds > 0.0 {
                    (snap.elapsed_seconds * 1000.0).round() as u64
                } else {
                    0
                };
                obj.insert(
                    "elapsedMilliseconds".to_string(),
                    serde_json::Value::Number(elapsed_ms.into()),
                );
            }
            Ok(Json(val).into_response())
        }
        None => Ok(StatusCode::NO_CONTENT.into_response()),
    }
}

async fn get_queue_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
) -> Result<impl IntoResponse, StatusCode> {
    check_auth(&headers, &state)?;
    let snap = state.player.snapshot().await;
    Ok(Json(serde_json::json!({ "items": snap.queue })))
}

async fn get_volume_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
) -> Result<impl IntoResponse, StatusCode> {
    check_auth(&headers, &state)?;
    let snap = state.player.snapshot().await;
    Ok(Json(snap.volume))
}

async fn get_repeat_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
) -> Result<impl IntoResponse, StatusCode> {
    check_auth(&headers, &state)?;
    let snap = state.player.snapshot().await;
    Ok(Json(serde_json::json!({ "mode": snap.repeat_mode })))
}

async fn get_shuffle_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
) -> Result<impl IntoResponse, StatusCode> {
    check_auth(&headers, &state)?;
    let snap = state.player.snapshot().await;
    Ok(Json(serde_json::json!({ "state": snap.shuffle })))
}

async fn get_like_state_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
) -> Result<impl IntoResponse, StatusCode> {
    check_auth(&headers, &state)?;
    let snap = state.player.snapshot().await;
    Ok(Json(serde_json::json!({ "state": snap.like_state })))
}

async fn get_plugins_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
) -> Result<impl IntoResponse, StatusCode> {
    check_auth(&headers, &state)?;
    let cfg = state.config_store.get();
    let list: Vec<_> = registry::catalog()
        .iter()
        .map(|p| {
            serde_json::json!({
                "id": p.id,
                "name": p.name,
                "category": p.category,
                "runtime": p.runtime,
                "enabled": cfg.is_plugin_enabled(p.id),
            })
        })
        .collect();
    Ok(Json(list))
}

fn dispatch_cmd(state: &ApiState, cmd: PlayerControlCommand) -> StatusCode {
    match state.cmd_tx.try_send(cmd) {
        Ok(()) => StatusCode::NO_CONTENT,
        Err(mpsc::error::TrySendError::Full(_)) => {
            warn!("API command channel full; returning 429");
            StatusCode::TOO_MANY_REQUESTS
        }
        Err(mpsc::error::TrySendError::Closed(_)) => {
            warn!("API command receiver dropped");
            StatusCode::SERVICE_UNAVAILABLE
        }
    }
}

async fn previous_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(&state, PlayerControlCommand::Previous))
}

async fn next_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(&state, PlayerControlCommand::Next))
}

async fn play_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(&state, PlayerControlCommand::Play))
}

async fn pause_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(&state, PlayerControlCommand::Pause))
}

async fn play_playlist_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
    Json(payload): Json<PlayPlaylistPayload>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    reject_browser_origin(&headers)?;
    let pid = payload.playlist_id.trim();
    let valid = (2..=128).contains(&pid.len())
        && pid
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !valid {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(dispatch_cmd(
        &state,
        PlayerControlCommand::PlayPlaylist(pid.to_string()),
    ))
}

async fn toggle_play_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(&state, PlayerControlCommand::TogglePlay))
}

async fn like_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(&state, PlayerControlCommand::Like))
}

async fn dislike_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(&state, PlayerControlCommand::Dislike))
}

async fn shuffle_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(&state, PlayerControlCommand::Shuffle))
}

async fn toggle_mute_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(&state, PlayerControlCommand::ToggleMute))
}

async fn set_volume_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<VolumePayload>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(
        &state,
        PlayerControlCommand::SetVolume(body.volume.min(100)),
    ))
}

async fn seek_to_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<SeekPayload>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(
        &state,
        PlayerControlCommand::SeekTo(body.seconds.max(0.0)),
    ))
}

async fn switch_repeat_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
    body: Option<Json<RepeatPayload>>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    let mode = match body {
        Some(Json(p)) if p.mode.is_some() => p.mode,
        Some(Json(p)) if p.iteration.is_some() => {
            let mut m = state.player.snapshot().await.repeat_mode;
            for _ in 0..p.iteration.unwrap_or(1).min(3) {
                m = m.next();
            }
            Some(m)
        }
        _ => None,
    };
    Ok(dispatch_cmd(&state, PlayerControlCommand::SwitchRepeat(mode)))
}

async fn go_back_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(&state, PlayerControlCommand::GoBack))
}

async fn go_forward_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(&state, PlayerControlCommand::GoForward))
}

async fn fullscreen_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<FullscreenPayload>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(
        &state,
        PlayerControlCommand::SetFullscreen(body.state),
    ))
}

async fn add_queue_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<AddQueuePayload>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    let insert_next = body
        .insert_position
        .as_deref()
        .is_some_and(|p| p == "INSERT_AFTER_CURRENT_VIDEO");
    Ok(dispatch_cmd(
        &state,
        PlayerControlCommand::AddToQueue {
            video_id: body.video_id,
            insert_next,
        },
    ))
}

async fn delete_queue_handler(
    headers: HeaderMap,
    Path(index): Path<usize>,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(
        &state,
        PlayerControlCommand::RemoveFromQueue(index),
    ))
}

async fn play_index_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<PlayIndexPayload>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(
        &state,
        PlayerControlCommand::PlayQueueIndex(body.index),
    ))
}

async fn search_handler(
    headers: HeaderMap,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<SearchPayload>,
) -> Result<StatusCode, StatusCode> {
    check_auth(&headers, &state)?;
    Ok(dispatch_cmd(&state, PlayerControlCommand::Search(body.query)))
}

async fn ws_handler(
    headers: HeaderMap,
    ws: WebSocketUpgrade,
    axum::Extension(ws_permits): axum::Extension<Arc<tokio::sync::Semaphore>>,
    State(state): State<Arc<ApiState>>,
) -> Result<impl IntoResponse, StatusCode> {
    let cfg: ApiServerConfig = state.config_store.get().plugin_config("api-server");
    if cfg.auth_strategy == AuthStrategy::None {
        reject_browser_origin(&headers)?;
    }
    check_auth(&headers, &state)?;
    let permit = ws_permits
        .try_acquire_owned()
        .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
    Ok(ws
        .max_message_size(64 * 1024)
        .max_frame_size(64 * 1024)
        .on_upgrade(move |socket| handle_ws(socket, state, permit)))
}

async fn handle_ws(
    mut socket: WebSocket,
    state: Arc<ApiState>,
    _permit: tokio::sync::OwnedSemaphorePermit,
) {
    let snap = state.player.snapshot().await;
    if let Ok(initial) = serde_json::to_string(&serde_json::json!({
        "type": "PLAYER_INFO",
        "song": snap.current_song,
        "isPlaying": snap.is_playing,
        "position": snap.elapsed_seconds,
        "volume": snap.volume.state,
        "muted": snap.volume.is_muted,
        "repeat": snap.repeat_mode,
        "shuffle": snap.shuffle,
    })) && tokio::time::timeout(
        std::time::Duration::from_secs(5),
        socket.send(Message::Text(initial.into())),
    )
    .await
    .is_err()
    {
        return;
    }

    let mut rx = state.player.subscribe();
    loop {
        tokio::select! {
            recv = rx.recv() => {
                match recv {
                    Ok(evt) => {
                        if let Ok(text) = serde_json::to_string(&evt) {
                            let send_res = tokio::time::timeout(
                                std::time::Duration::from_secs(5),
                                socket.send(Message::Text(text.into())),
                            )
                            .await;
                            if !matches!(send_res, Ok(Ok(()))) {
                                break;
                            }
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
            ws_msg = socket.recv() => {
                match ws_msg {
                    Some(Ok(Message::Text(txt))) => {
                        if let Ok(cmd) = serde_json::from_str::<PlayerControlCommand>(&txt)
                            && is_allowed_remote_command(&cmd)
                        {
                            let _ = state.cmd_tx.try_send(cmd);
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hmac_token_is_deterministic_and_hex() {
        let tok = issue_token("my-secret", "client-1");
        assert_eq!(tok.len(), 64);
        assert_eq!(tok, issue_token("my-secret", "client-1"));
        assert_ne!(tok, issue_token("other-secret", "client-1"));
        assert!(constant_time_eq(&tok, &tok));
        assert!(!constant_time_eq(&tok, "0000"));
    }
}
