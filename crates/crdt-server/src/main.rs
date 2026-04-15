use std::collections::HashMap;
use std::env;
use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::ws::{self, WebSocket};
use axum::extract::{Path, State, WebSocketUpgrade};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Serialize;
use tokio::sync::{broadcast, RwLock};
use tracing::{info, warn};

use crdt_core::{Entity, Scene, HLC};
use crdt_transport::{decode, encode, Message};

// ── Room state ────────────────────────────────────────────────

struct Room {
    scene: Scene,
    tx: broadcast::Sender<Vec<u8>>,
}

impl Room {
    fn new() -> Self {
        let (tx, _) = broadcast::channel(256);
        Self {
            scene: Scene::new(),
            tx,
        }
    }
}

// ── App state ─────────────────────────────────────────────────

#[derive(Clone)]
struct AppState {
    rooms: Arc<RwLock<HashMap<String, Arc<RwLock<Room>>>>>,
    auth_secret: String,
}

// ── Request / Response types ──────────────────────────────────

#[derive(Serialize)]
struct CreateRoomResponse {
    room_id: String,
    token: String,
}

// ── Handlers ──────────────────────────────────────────────────

async fn health() -> impl IntoResponse {
    Json(serde_json::json!({ "status": "ok" }))
}

async fn create_room(State(state): State<AppState>) -> impl IntoResponse {
    let room_id = uuid::Uuid::new_v4().to_string();
    let token = format!("{}:{}", state.auth_secret, room_id);

    let room = Arc::new(RwLock::new(Room::new()));
    state.rooms.write().await.insert(room_id.clone(), room);

    (
        StatusCode::CREATED,
        Json(CreateRoomResponse { room_id, token }),
    )
}

async fn ws_upgrade(
    ws: WebSocketUpgrade,
    Path(room_id): Path<String>,
    State(state): State<AppState>,
) -> impl IntoResponse {
    let rooms = state.rooms.read().await;
    let room = match rooms.get(&room_id) {
        Some(r) => r.clone(),
        None => {
            return (StatusCode::NOT_FOUND, "room not found").into_response();
        }
    };
    drop(rooms);

    ws.on_upgrade(move |socket| handle_ws(socket, room))
}

async fn handle_ws(mut socket: WebSocket, room: Arc<RwLock<Room>>) {
    let mut rx = {
        let room_guard = room.read().await;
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
                                // Respond with empty ops for now (full sync not yet implemented)
                                let resp = Message::SyncResponse { ops: vec![] };
                                if let Ok(bytes) = encode(&resp) {
                                    let _ = socket.send(ws::Message::Binary(bytes.into())).await;
                                }
                            }
                            Ok(Message::OpBroadcast { ref op, sender }) => {
                                // Apply operation to room state
                                let mut room_guard = room.write().await;
                                apply_operation(&mut room_guard.scene, op, sender);
                                // Broadcast to all peers
                                let _ = room_guard.tx.send(data.to_vec());
                            }
                            Ok(Message::Presence { .. }) => {
                                let room_guard = room.read().await;
                                let _ = room_guard.tx.send(data.to_vec());
                            }
                            Ok(Message::SyncResponse { .. }) => {
                                // Clients shouldn't send this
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
                    Ok(data) => {
                        if socket.send(ws::Message::Binary(data.into())).await.is_err() {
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
}

fn apply_operation(scene: &mut Scene, op: &crdt_core::Operation, _sender: u64) {
    match op {
        crdt_core::Operation::AddEntity {
            entity_id,
            components,
        } => {
            let clock = HLC::new(0);
            let mut entity = Entity::new(components.name.clone().unwrap_or_default(), clock);
            if let Some(x) = components.x {
                entity.transform.x.set(x, clock);
            }
            if let Some(y) = components.y {
                entity.transform.y.set(y, clock);
            }
            scene.insert(*entity_id, entity, clock);
        }
        crdt_core::Operation::RemoveEntity { entity_id } => {
            let clock = HLC::new(0);
            scene.remove(entity_id, clock);
        }
        crdt_core::Operation::UpdateComponent {
            entity_id,
            component,
            timestamp,
        } => {
            if let Some(entity) = scene.get_mut(entity_id) {
                use crdt_core::ComponentUpdate;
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

    let auth_secret = env::var("CRDT_AUTH_SECRET").unwrap_or_else(|_| "dev-secret".into());

    let state = AppState {
        rooms: Arc::new(RwLock::new(HashMap::new())),
        auth_secret,
    };

    let app = Router::new()
        .route("/health", get(health))
        .route("/rooms", post(create_room))
        .route("/rooms/{id}/ws", get(ws_upgrade))
        .with_state(state);

    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    info!("Starting CRDT server on {}", addr);
    let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
    axum::serve(listener, app).await.unwrap();
}
