use std::collections::HashMap;
use std::env;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::sync::Arc;

use axum::extract::ws::{self, WebSocket};
use axum::extract::{Path, Query, State, WebSocketUpgrade};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, RwLock};
use tracing::{error, info, warn};

use crdt_core::{ComponentUpdate, Entity, LWWRegister, Operation, Scene, HLC};
use crdt_transport::{decode, encode, Message};

// ── Room state ────────────────────────────────────────────────

#[derive(Clone)]
struct BroadcastEnvelope {
    origin: u64,
    payload: Vec<u8>,
}

struct Room {
    token: String,
    scene: Scene,
    tx: broadcast::Sender<BroadcastEnvelope>,
    /// Per-client HLC state keyed by replica ID.
    client_clocks: HashMap<u64, HLC>,
}

impl Room {
    fn new(token: String) -> Self {
        let (tx, _) = broadcast::channel(256);
        Self {
            token,
            scene: Scene::new(),
            tx,
            client_clocks: HashMap::new(),
        }
    }
}

// ── App state ─────────────────────────────────────────────────

/// Global counter for assigning unique replica IDs to connecting clients.
static NEXT_REPLICA_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone)]
struct AppState {
    rooms: Arc<RwLock<HashMap<String, Arc<RwLock<Room>>>>>,
    auth_secret: Option<String>,
}

impl AppState {
    fn new(auth_secret: Option<String>) -> Self {
        let auth_secret = auth_secret.filter(|s| !s.is_empty());
        Self {
            rooms: Arc::new(RwLock::new(HashMap::new())),
            auth_secret,
        }
    }
}

// ── Request / Response types ──────────────────────────────────

#[derive(Serialize)]
struct CreateRoomResponse {
    room_id: String,
    token: String,
}

#[derive(Deserialize)]
struct WsAuthQuery {
    token: Option<String>,
}

// ── Auth helpers ──────────────────────────────────────────────

/// Compare two byte slices in constant time with respect to matching prefix.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        let x = a.get(i).copied().unwrap_or(0) as usize;
        let y = b.get(i).copied().unwrap_or(0) as usize;
        diff |= x ^ y;
    }
    diff == 0
}

/// Generate a random 244-bit (64 hex char) per-room capability token.
fn generate_room_token() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

/// Extract a token/secret from `Authorization: Bearer <val>` or a fallback header.
fn extract_auth_value<'a>(headers: &'a HeaderMap, fallback_header: &str) -> Option<&'a str> {
    if let Some(auth) = headers.get(header::AUTHORIZATION) {
        if let Ok(value) = auth.to_str() {
            if let Some((scheme, token)) = value.split_once(' ') {
                let token = token.trim();
                if scheme.eq_ignore_ascii_case("bearer") && !token.is_empty() {
                    return Some(token);
                }
            }
        }
    }
    headers
        .get(fallback_header)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

// ── Router & Handlers ─────────────────────────────────────────

fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/rooms", post(create_room))
        .route("/rooms/{id}/ws", get(ws_upgrade))
        .with_state(state)
}

async fn health() -> impl IntoResponse {
    Json(serde_json::json!({ "status": "ok" }))
}

async fn create_room(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    if let Some(ref expected) = state.auth_secret {
        let provided = extract_auth_value(&headers, "x-auth-secret");
        if !provided.is_some_and(|p| constant_time_eq(p.as_bytes(), expected.as_bytes())) {
            return (StatusCode::UNAUTHORIZED, "unauthorized").into_response();
        }
    }

    let room_id = uuid::Uuid::new_v4().to_string();
    let token = generate_room_token();

    let room = Arc::new(RwLock::new(Room::new(token.clone())));
    state.rooms.write().await.insert(room_id.clone(), room);

    (
        StatusCode::CREATED,
        Json(CreateRoomResponse { room_id, token }),
    )
        .into_response()
}

async fn ws_upgrade(
    ws: WebSocketUpgrade,
    Path(room_id): Path<String>,
    Query(query): Query<WsAuthQuery>,
    headers: HeaderMap,
    State(state): State<AppState>,
) -> impl IntoResponse {
    let provided_token = query
        .token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| extract_auth_value(&headers, "x-room-token"));

    // Keep the rooms read lock until after token verification and cloning so
    // unauthenticated requests cannot delay cleanup and valid upgrades cannot
    // race against empty-room removal.
    let room = {
        let rooms = state.rooms.read().await;
        let room_ref = match rooms.get(&room_id) {
            Some(r) => r,
            None => {
                return (StatusCode::NOT_FOUND, "room not found").into_response();
            }
        };

        let provided = match provided_token {
            Some(t) => t,
            None => {
                return (StatusCode::UNAUTHORIZED, "missing room token").into_response();
            }
        };

        let authorized = {
            let room_guard = room_ref.read().await;
            constant_time_eq(provided.as_bytes(), room_guard.token.as_bytes())
        };
        if !authorized {
            return (StatusCode::FORBIDDEN, "invalid room token").into_response();
        }

        room_ref.clone()
    };

    // Assign a unique replica ID for this connection
    let replica_id = NEXT_REPLICA_ID.fetch_add(1, AtomicOrdering::Relaxed);

    ws.on_upgrade(move |socket| handle_ws(socket, state, room_id, room, replica_id))
}

async fn handle_ws(
    mut socket: WebSocket,
    state: AppState,
    room_id: String,
    room: Arc<RwLock<Room>>,
    replica_id: u64,
) {
    // Register client clock and subscribe to broadcasts
    let mut rx = {
        let mut room_guard = room.write().await;
        room_guard
            .client_clocks
            .insert(replica_id, HLC::new(replica_id));
        room_guard.tx.subscribe()
    };

    // Main loop: relay messages between the WebSocket client and the room
    loop {
        tokio::select! {
            // Message from this client
            msg = socket.recv() => {
                match msg {
                    Some(Ok(ws::Message::Binary(data))) => {
                        match decode(&data) {
                            Ok(Message::SyncRequest { .. }) => {
                                let room_guard = room.read().await;
                                let ops = scene_to_ops(&room_guard.scene);
                                let resp = Message::SyncResponse { ops };
                                match encode(&resp) {
                                    Ok(bytes) => {
                                        if let Err(e) = socket.send(ws::Message::Binary(bytes.into())).await {
                                            warn!("failed to send sync response: {}", e);
                                            break;
                                        }
                                    }
                                    Err(e) => {
                                        error!("failed to encode sync response: {}", e);
                                    }
                                }
                            }
                            Ok(Message::OpBroadcast { ref op, .. }) => {
                                let mut room_guard = room.write().await;
                                let room_ref = &mut *room_guard;
                                let client_clock = room_ref
                                    .client_clocks
                                    .entry(replica_id)
                                    .or_insert_with(|| HLC::new(replica_id));
                                let normalized_op = apply_operation(&mut room_ref.scene, op, client_clock);

                                // Overwrite client-supplied sender with server-assigned replica ID
                                // and include the resolved HLC timestamp so all peers converge.
                                let outbound = Message::OpBroadcast {
                                    op: normalized_op,
                                    sender: replica_id,
                                };
                                match encode(&outbound) {
                                    Ok(payload) => {
                                        if room_ref.tx.receiver_count() > 1 {
                                            if let Err(e) = room_ref.tx.send(BroadcastEnvelope {
                                                origin: replica_id,
                                                payload,
                                            }) {
                                                warn!("failed to broadcast operation: {}", e);
                                            }
                                        }
                                    }
                                    Err(e) => {
                                        error!("failed to encode outbound operation: {}", e);
                                    }
                                }
                            }
                            Ok(Message::Presence { cursor, name, .. }) => {
                                let room_guard = room.read().await;
                                let outbound = Message::Presence {
                                    replica_id,
                                    cursor,
                                    name,
                                };
                                match encode(&outbound) {
                                    Ok(payload) => {
                                        if room_guard.tx.receiver_count() > 1 {
                                            if let Err(e) = room_guard.tx.send(BroadcastEnvelope {
                                                origin: replica_id,
                                                payload,
                                            }) {
                                                warn!("failed to broadcast presence: {}", e);
                                            }
                                        }
                                    }
                                    Err(e) => {
                                        error!("failed to encode outbound presence: {}", e);
                                    }
                                }
                            }
                            Ok(Message::SyncResponse { .. }) => {
                                warn!("received unexpected SyncResponse from client");
                            }
                            Err(e) => {
                                warn!("failed to decode message: {}", e);
                            }
                        }
                    }
                    Some(Ok(ws::Message::Close(_))) | None => break,
                    _ => {}
                }
            }
            // Broadcast message from room to this client
            msg = rx.recv() => {
                match msg {
                    Ok(env) => {
                        if env.origin == replica_id {
                            continue;
                        }
                        if let Err(e) = socket.send(ws::Message::Binary(env.payload.into())).await {
                            warn!("failed to send to client, disconnecting: {}", e);
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(n)) => {
                        warn!("client lagged by {} messages", n);
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    }

    drop(rx);

    // Clean up client clock and remove the room once the last client disconnects.
    // Lock order matches `ws_upgrade` (`state.rooms` before `room`).
    let mut rooms = state.rooms.write().await;
    {
        let mut room_guard = room.write().await;
        room_guard.client_clocks.remove(&replica_id);
    }
    if let Some(entry) = rooms.get(&room_id) {
        if Arc::ptr_eq(entry, &room) && Arc::strong_count(&room) == 2 {
            rooms.remove(&room_id);
            info!("Removed empty room {}", room_id);
        }
    }
}

/// Convert the current scene state into a list of operations that reconstruct it,
/// preserving each entity's `add_clock` and every component field's original HLC timestamp.
/// Used for full-state sync when a new client joins.
fn scene_to_ops(scene: &Scene) -> Vec<Operation> {
    let mut ops = Vec::new();
    for (entity_id, entity, add_clock) in scene.iter_with_clocks() {
        // Emit an AddEntity preserving the original add_clock
        ops.push(Operation::AddEntity {
            entity_id: *entity_id,
            components: crdt_core::EntityComponents {
                name: Some(entity.meta.name.get().clone()),
                x: Some(*entity.transform.x.get()),
                y: Some(*entity.transform.y.get()),
                shape: Some(entity.visual.shape.get().clone()),
                color: Some(entity.visual.color.get().clone()),
            },
            timestamp: Some(add_clock),
        });

        // Emit UpdateComponent ops for all fields to preserve exact timestamps
        let emit = |comp: ComponentUpdate, timestamp: HLC| Operation::UpdateComponent {
            entity_id: *entity_id,
            component: comp,
            timestamp,
        };
        ops.push(emit(
            ComponentUpdate::Rotation(*entity.transform.rotation.get()),
            *entity.transform.rotation.timestamp(),
        ));
        ops.push(emit(
            ComponentUpdate::ScaleX(*entity.transform.scale_x.get()),
            *entity.transform.scale_x.timestamp(),
        ));
        ops.push(emit(
            ComponentUpdate::ScaleY(*entity.transform.scale_y.get()),
            *entity.transform.scale_y.timestamp(),
        ));
        ops.push(emit(
            ComponentUpdate::TransformX(*entity.transform.x.get()),
            *entity.transform.x.timestamp(),
        ));
        ops.push(emit(
            ComponentUpdate::TransformY(*entity.transform.y.get()),
            *entity.transform.y.timestamp(),
        ));
        ops.push(emit(
            ComponentUpdate::Mass(*entity.physics.mass.get()),
            *entity.physics.mass.timestamp(),
        ));
        ops.push(emit(
            ComponentUpdate::Restitution(*entity.physics.restitution.get()),
            *entity.physics.restitution.timestamp(),
        ));
        ops.push(emit(
            ComponentUpdate::VelocityX(*entity.physics.velocity_x.get()),
            *entity.physics.velocity_x.timestamp(),
        ));
        ops.push(emit(
            ComponentUpdate::VelocityY(*entity.physics.velocity_y.get()),
            *entity.physics.velocity_y.timestamp(),
        ));
        ops.push(emit(
            ComponentUpdate::IsStatic(*entity.physics.is_static.get()),
            *entity.physics.is_static.timestamp(),
        ));
        ops.push(emit(
            ComponentUpdate::Shape(entity.visual.shape.get().clone()),
            *entity.visual.shape.timestamp(),
        ));
        ops.push(emit(
            ComponentUpdate::Color(entity.visual.color.get().clone()),
            *entity.visual.color.timestamp(),
        ));
        ops.push(emit(
            ComponentUpdate::Width(*entity.visual.width.get()),
            *entity.visual.width.timestamp(),
        ));
        ops.push(emit(
            ComponentUpdate::Height(*entity.visual.height.get()),
            *entity.visual.height.timestamp(),
        ));
        ops.push(emit(
            ComponentUpdate::Radius(*entity.visual.radius.get()),
            *entity.visual.radius.timestamp(),
        ));
        ops.push(emit(
            ComponentUpdate::Name(entity.meta.name.get().clone()),
            *entity.meta.name.timestamp(),
        ));
    }
    ops
}

fn resolve_op_clock(timestamp: Option<HLC>, client_clock: &mut HLC) -> HLC {
    match timestamp {
        Some(ts) => {
            client_clock.update(&ts);
            ts
        }
        None => {
            client_clock.tick();
            *client_clock
        }
    }
}

fn apply_operation(scene: &mut Scene, op: &Operation, client_clock: &mut HLC) -> Operation {
    match op {
        Operation::AddEntity {
            entity_id,
            components,
            timestamp,
        } => {
            let clock = resolve_op_clock(*timestamp, client_clock);
            let mut entity = Entity::new(components.name.clone().unwrap_or_default(), clock);
            if let Some(x) = components.x {
                entity.transform.x = LWWRegister::new(x, clock);
            }
            if let Some(y) = components.y {
                entity.transform.y = LWWRegister::new(y, clock);
            }
            if let Some(ref shape) = components.shape {
                entity.visual.shape = LWWRegister::new(shape.clone(), clock);
            }
            if let Some(ref color) = components.color {
                entity.visual.color = LWWRegister::new(color.clone(), clock);
            }
            scene.insert(*entity_id, entity, clock);
            Operation::AddEntity {
                entity_id: *entity_id,
                components: components.clone(),
                timestamp: Some(clock),
            }
        }
        Operation::RemoveEntity {
            entity_id,
            timestamp,
        } => {
            let clock = resolve_op_clock(*timestamp, client_clock);
            scene.remove(entity_id, clock);
            Operation::RemoveEntity {
                entity_id: *entity_id,
                timestamp: Some(clock),
            }
        }
        Operation::UpdateComponent {
            entity_id,
            component,
            timestamp,
        } => {
            client_clock.update(timestamp);
            if let Some(entity) = scene.get_mut(entity_id) {
                match component {
                    ComponentUpdate::TransformX(v) => entity.transform.x.set(*v, *timestamp),
                    ComponentUpdate::TransformY(v) => entity.transform.y.set(*v, *timestamp),
                    ComponentUpdate::Rotation(v) => entity.transform.rotation.set(*v, *timestamp),
                    ComponentUpdate::ScaleX(v) => entity.transform.scale_x.set(*v, *timestamp),
                    ComponentUpdate::ScaleY(v) => entity.transform.scale_y.set(*v, *timestamp),
                    ComponentUpdate::Mass(v) => entity.physics.mass.set(*v, *timestamp),
                    ComponentUpdate::Restitution(v) => {
                        entity.physics.restitution.set(*v, *timestamp);
                    }
                    ComponentUpdate::VelocityX(v) => {
                        entity.physics.velocity_x.set(*v, *timestamp);
                    }
                    ComponentUpdate::VelocityY(v) => {
                        entity.physics.velocity_y.set(*v, *timestamp);
                    }
                    ComponentUpdate::IsStatic(v) => entity.physics.is_static.set(*v, *timestamp),
                    ComponentUpdate::Shape(v) => entity.visual.shape.set(v.clone(), *timestamp),
                    ComponentUpdate::Color(v) => entity.visual.color.set(v.clone(), *timestamp),
                    ComponentUpdate::Width(v) => entity.visual.width.set(*v, *timestamp),
                    ComponentUpdate::Height(v) => entity.visual.height.set(*v, *timestamp),
                    ComponentUpdate::Radius(v) => entity.visual.radius.set(*v, *timestamp),
                    ComponentUpdate::Name(v) => entity.meta.name.set(v.clone(), *timestamp),
                }
            }
            op.clone()
        }
    }
}

// ── Main ──────────────────────────────────────────────────────

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let port: u16 = env::var("CRDT_SERVER_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(8080);

    let auth_secret = env::var("CRDT_AUTH_SECRET").ok();
    let state = AppState::new(auth_secret);
    let app = build_router(state);

    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    info!("Starting CRDT server on {}", addr);
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind server address");
    axum::serve(listener, app)
        .await
        .expect("server terminated unexpectedly");
}

// ── Tests ─────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    async fn spawn_server(auth_secret: Option<String>) -> (SocketAddr, AppState) {
        let state = AppState::new(auth_secret);
        let app = build_router(state.clone());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        (addr, state)
    }

    async fn send_http(addr: SocketAddr, request: &str) -> (u16, String, Vec<u8>) {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).await.unwrap();
        let header_end = buf
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .expect("missing header terminator");
        let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
        let status: u16 = head
            .lines()
            .next()
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        (status, head, buf[header_end + 4..].to_vec())
    }

    async fn post_rooms(addr: SocketAddr, extra_headers: &str) -> (u16, String) {
        let req = format!(
            "POST /rooms HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\nConnection: close\r\n{}\r\n",
            extra_headers
        );
        let (status, _, body) = send_http(addr, &req).await;
        (status, String::from_utf8_lossy(&body).to_string())
    }

    struct RawWsClient {
        stream: TcpStream,
        buf: Vec<u8>,
    }

    impl RawWsClient {
        async fn connect(addr: SocketAddr, path: &str, extra_headers: &str) -> Result<Self, u16> {
            let mut stream = TcpStream::connect(addr).await.unwrap();
            let req = format!(
                "GET {} HTTP/1.1\r\n\
                 Host: 127.0.0.1\r\n\
                 Upgrade: websocket\r\n\
                 Connection: Upgrade\r\n\
                 Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
                 Sec-WebSocket-Version: 13\r\n\
                 {}\r\n",
                path, extra_headers
            );
            stream.write_all(req.as_bytes()).await.unwrap();

            let mut buf = Vec::new();
            let header_end = loop {
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos;
                }
                let mut tmp = [0u8; 1024];
                let n = stream.read(&mut tmp).await.unwrap();
                assert!(n > 0, "connection closed before HTTP response");
                buf.extend_from_slice(&tmp[..n]);
            };
            let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
            let status: u16 = head
                .lines()
                .next()
                .unwrap()
                .split_whitespace()
                .nth(1)
                .unwrap()
                .parse()
                .unwrap();
            if status != 101 {
                return Err(status);
            }
            Ok(Self {
                stream,
                buf: buf[header_end + 4..].to_vec(),
            })
        }

        async fn send_binary(&mut self, payload: &[u8]) {
            let mask = [0x12u8, 0x34, 0x56, 0x78];
            let mut frame = Vec::with_capacity(payload.len() + 14);
            frame.push(0x82); // FIN + binary
            if payload.len() < 126 {
                frame.push(0x80 | payload.len() as u8);
            } else if payload.len() <= u16::MAX as usize {
                frame.push(0x80 | 126);
                frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
            } else {
                frame.push(0x80 | 127);
                frame.extend_from_slice(&(payload.len() as u64).to_be_bytes());
            }
            frame.extend_from_slice(&mask);
            for (i, b) in payload.iter().enumerate() {
                frame.push(b ^ mask[i % 4]);
            }
            self.stream.write_all(&frame).await.unwrap();
        }

        async fn ensure_bytes(&mut self, needed: usize) {
            while self.buf.len() < needed {
                let mut tmp = [0u8; 4096];
                let n = self.stream.read(&mut tmp).await.unwrap();
                assert!(n > 0, "unexpected EOF waiting for WebSocket frame");
                self.buf.extend_from_slice(&tmp[..n]);
            }
        }

        async fn recv_binary(&mut self) -> Vec<u8> {
            self.ensure_bytes(2).await;
            let opcode = self.buf[0] & 0x0f;
            assert_eq!(opcode, 0x02, "expected binary frame, got opcode {}", opcode);
            let len_byte = self.buf[1] & 0x7f;
            let (header_len, payload_len) = if len_byte < 126 {
                (2, len_byte as usize)
            } else if len_byte == 126 {
                self.ensure_bytes(4).await;
                let len = u16::from_be_bytes([self.buf[2], self.buf[3]]) as usize;
                (4, len)
            } else {
                self.ensure_bytes(10).await;
                let len = u64::from_be_bytes(self.buf[2..10].try_into().unwrap()) as usize;
                (10, len)
            };
            self.ensure_bytes(header_end(header_len, payload_len)).await;
            let payload = self.buf[header_len..header_len + payload_len].to_vec();
            self.buf.drain(..header_len + payload_len);
            payload
        }

        async fn close(mut self) {
            let close_frame = [0x88u8, 0x80, 0x00, 0x00, 0x00, 0x00];
            let _ = self.stream.write_all(&close_frame).await;
            let _ = self.stream.shutdown().await;
        }
    }

    fn header_end(header_len: usize, payload_len: usize) -> usize {
        header_len + payload_len
    }

    #[test]
    fn test_constant_time_eq() {
        assert!(constant_time_eq(b"secret", b"secret"));
        assert!(!constant_time_eq(b"secret", b"secreT"));
        assert!(!constant_time_eq(b"secret", b"short"));
        assert!(!constant_time_eq(b"", b"a"));
        assert!(constant_time_eq(b"", b""));
    }

    #[test]
    fn test_scene_to_ops_preserves_original_timestamps() {
        let mut scene = Scene::new();
        let entity_id = uuid::Uuid::new_v4();
        let add_clock = HLC::with_time(1, 100);
        let x_clock = HLC::with_time(2, 150);
        let name_clock = HLC::with_time(3, 200);

        let mut entity = Entity::new("initial".into(), add_clock);
        entity.transform.x.set(42.0, x_clock);
        entity.meta.name.set("renamed".into(), name_clock);
        scene.insert(entity_id, entity, add_clock);

        let ops = scene_to_ops(&scene);

        let mut reconstructed = Scene::new();
        let mut clock = HLC::with_time(99, 9999);
        for op in &ops {
            apply_operation(&mut reconstructed, op, &mut clock);
        }

        let got = reconstructed.get(&entity_id).unwrap();
        assert_eq!(*got.transform.x.get(), 42.0);
        assert_eq!(*got.transform.x.timestamp(), x_clock);
        assert_eq!(*got.meta.name.get(), "renamed");
        assert_eq!(*got.meta.name.timestamp(), name_clock);
        assert_eq!(*got.physics.mass.timestamp(), add_clock);
        assert_eq!(
            reconstructed.iter_with_clocks().next().unwrap().2,
            add_clock
        );
    }

    #[tokio::test]
    async fn test_create_room_requires_secret_and_never_leaks_it() {
        let secret = "super-sensitive-auth-secret-12345";
        let (addr, _state) = spawn_server(Some(secret.to_string())).await;

        // Missing secret -> 401
        let (status, _) = post_rooms(addr, "").await;
        assert_eq!(status, 401);

        // Wrong secret -> 401
        let (status, _) = post_rooms(addr, "Authorization: Bearer wrong-secret\r\n").await;
        assert_eq!(status, 401);

        // Valid Authorization: Bearer -> 201 and no secret leak
        let (status, body) =
            post_rooms(addr, &format!("Authorization: Bearer {}\r\n", secret)).await;
        assert_eq!(status, 201);
        assert!(!body.contains(secret), "room response leaked auth_secret!");
        let json: serde_json::Value = serde_json::from_str(&body).unwrap();
        let token1 = json["token"].as_str().unwrap().to_string();
        assert!(!token1.is_empty());

        // Valid x-auth-secret -> 201 with a distinct random token
        let (status, body) = post_rooms(addr, &format!("x-auth-secret: {}\r\n", secret)).await;
        assert_eq!(status, 201);
        assert!(!body.contains(secret), "room response leaked auth_secret!");
        let json2: serde_json::Value = serde_json::from_str(&body).unwrap();
        let token2 = json2["token"].as_str().unwrap().to_string();
        assert_ne!(token1, token2);
    }

    #[tokio::test]
    async fn test_ws_auth_enforcement() {
        let (addr, _state) = spawn_server(None).await;
        let (status, body) = post_rooms(addr, "").await;
        assert_eq!(status, 201);
        let json: serde_json::Value = serde_json::from_str(&body).unwrap();
        let room_id = json["room_id"].as_str().unwrap();
        let token = json["token"].as_str().unwrap();

        // Missing room -> 404
        let err = RawWsClient::connect(addr, "/rooms/nonexistent/ws?token=abc", "")
            .await
            .err()
            .unwrap();
        assert_eq!(err, 404);

        // Missing token -> 401
        let err = RawWsClient::connect(addr, &format!("/rooms/{}/ws", room_id), "")
            .await
            .err()
            .unwrap();
        assert_eq!(err, 401);

        // Invalid token -> 403
        let err = RawWsClient::connect(addr, &format!("/rooms/{}/ws?token=wrong", room_id), "")
            .await
            .err()
            .unwrap();
        assert_eq!(err, 403);

        // Valid query token -> 101
        let client_q =
            RawWsClient::connect(addr, &format!("/rooms/{}/ws?token={}", room_id, token), "")
                .await
                .unwrap();

        // Valid Authorization: Bearer token -> 101
        let client_b = RawWsClient::connect(
            addr,
            &format!("/rooms/{}/ws", room_id),
            &format!("Authorization: Bearer {}\r\n", token),
        )
        .await
        .unwrap();

        client_q.close().await;
        client_b.close().await;
    }

    #[tokio::test]
    async fn test_ws_sender_overwrite_no_echo_sync_timestamps_and_room_cleanup() {
        let (addr, state) = spawn_server(None).await;
        let (status, body) = post_rooms(addr, "").await;
        assert_eq!(status, 201);
        let json: serde_json::Value = serde_json::from_str(&body).unwrap();
        let room_id = json["room_id"].as_str().unwrap().to_string();
        let token = json["token"].as_str().unwrap().to_string();

        let ws_path = format!("/rooms/{}/ws?token={}", room_id, token);
        let mut client1 = RawWsClient::connect(addr, &ws_path, "").await.unwrap();
        let mut client2 = RawWsClient::connect(addr, &ws_path, "").await.unwrap();

        // Client 1 adds an entity with an explicit HLC and a spoofed sender ID.
        let entity_id = uuid::Uuid::new_v4();
        let add_ts = HLC::with_time(11, 100);
        let spoofed_sender = 999_999u64;
        let add_msg = Message::OpBroadcast {
            op: Operation::AddEntity {
                entity_id,
                components: crdt_core::EntityComponents {
                    name: Some("Box".into()),
                    x: Some(12.5),
                    y: Some(34.5),
                    shape: Some(crdt_core::Shape::Circle),
                    color: Some("#ff0000".into()),
                },
                timestamp: Some(add_ts),
            },
            sender: spoofed_sender,
        };
        client1.send_binary(&encode(&add_msg).unwrap()).await;

        // Client 2 receives the broadcast with server-assigned sender and identical timestamp.
        let raw = tokio::time::timeout(Duration::from_secs(2), client2.recv_binary())
            .await
            .expect("client2 did not receive broadcast");
        match decode(&raw).unwrap() {
            Message::OpBroadcast { op, sender } => {
                assert_ne!(sender, spoofed_sender, "server trusted spoofed sender");
                match op {
                    Operation::AddEntity {
                        entity_id: id,
                        timestamp,
                        ..
                    } => {
                        assert_eq!(id, entity_id);
                        assert_eq!(timestamp, Some(add_ts));
                    }
                    _ => panic!("expected AddEntity"),
                }
            }
            _ => panic!("expected OpBroadcast"),
        }

        // Client 1 must NOT receive its own echoed broadcast.
        let echo = tokio::time::timeout(Duration::from_millis(100), client1.recv_binary()).await;
        assert!(echo.is_err(), "server echoed op back to originating sender");

        // SyncRequest from client 2 preserves add_ts and initial component values/timestamps.
        let sync_req = Message::SyncRequest {
            state_vector: HashMap::new(),
        };
        client2.send_binary(&encode(&sync_req).unwrap()).await;
        let sync_raw = tokio::time::timeout(Duration::from_secs(2), client2.recv_binary())
            .await
            .expect("client2 did not receive SyncResponse");
        match decode(&sync_raw).unwrap() {
            Message::SyncResponse { ops } => {
                let mut synced_scene = Scene::new();
                let mut local_clock = HLC::with_time(42, 50_000);
                for op in &ops {
                    apply_operation(&mut synced_scene, op, &mut local_clock);
                }
                let entity = synced_scene.get(&entity_id).unwrap();
                assert_eq!(*entity.meta.name.get(), "Box");
                assert_eq!(*entity.transform.x.get(), 12.5);
                assert_eq!(*entity.transform.x.timestamp(), add_ts);
                assert_eq!(*entity.visual.shape.get(), crdt_core::Shape::Circle);
            }
            _ => panic!("expected SyncResponse"),
        }

        // Disconnect both clients and verify empty room cleanup.
        client1.close().await;
        client2.close().await;

        let mut removed = false;
        for _ in 0..40 {
            if !state.rooms.read().await.contains_key(&room_id) {
                removed = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(removed, "empty room was not cleaned up after disconnect");
    }
}
