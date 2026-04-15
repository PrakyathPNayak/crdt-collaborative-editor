use std::collections::HashMap;
use std::env;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::sync::Arc;

use axum::extract::ws::{self, WebSocket};
use axum::extract::{Path, State, WebSocketUpgrade};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Serialize;
use tokio::sync::{broadcast, RwLock};
use tracing::{error, info, warn};

use crdt_core::{ComponentUpdate, Entity, Operation, Scene, HLC};
use crdt_transport::{decode, encode, Message};

// ── Room state ────────────────────────────────────────────────

struct Room {
    scene: Scene,
    tx: broadcast::Sender<Vec<u8>>,
    /// Per-client HLC state keyed by replica ID.
    client_clocks: HashMap<u64, HLC>,
}

impl Room {
    fn new() -> Self {
        let (tx, _) = broadcast::channel(256);
        Self {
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

    // Assign a unique replica ID for this connection
    let replica_id = NEXT_REPLICA_ID.fetch_add(1, AtomicOrdering::Relaxed);

    ws.on_upgrade(move |socket| handle_ws(socket, room, replica_id))
}

async fn handle_ws(mut socket: WebSocket, room: Arc<RwLock<Room>>, replica_id: u64) {
    // Register client clock in room
    {
        let mut room_guard = room.write().await;
        room_guard
            .client_clocks
            .insert(replica_id, HLC::new(replica_id));
    }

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
                            Ok(Message::OpBroadcast { ref op, sender }) => {
                                let mut room_guard = room.write().await;
                                apply_operation(&mut room_guard.scene, op, sender);
                                // Update client clock if present
                                if let Some(clock) = room_guard.client_clocks.get_mut(&sender) {
                                    clock.tick();
                                }
                                if let Err(e) = room_guard.tx.send(data.to_vec()) {
                                    warn!("failed to broadcast operation: {}", e);
                                }
                            }
                            Ok(Message::Presence { .. }) => {
                                let room_guard = room.read().await;
                                if let Err(e) = room_guard.tx.send(data.to_vec()) {
                                    warn!("failed to broadcast presence: {}", e);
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
                    Ok(data) => {
                        if let Err(e) = socket.send(ws::Message::Binary(data.into())).await {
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

    // Clean up client clock on disconnect
    let mut room_guard = room.write().await;
    room_guard.client_clocks.remove(&replica_id);
}

/// Convert the current scene state into a list of operations that reconstruct it.
/// Used for full-state sync when a new client joins.
fn scene_to_ops(scene: &Scene) -> Vec<Operation> {
    let mut ops = Vec::new();
    for (entity_id, entity) in scene.iter() {
        // Emit an AddEntity for each visible entity
        ops.push(Operation::AddEntity {
            entity_id: *entity_id,
            components: crdt_core::EntityComponents {
                name: Some(entity.meta.name.get().clone()),
                x: Some(*entity.transform.x.get()),
                y: Some(*entity.transform.y.get()),
                shape: Some(entity.visual.shape.get().clone()),
                color: Some(entity.visual.color.get().clone()),
            },
        });

        // Emit UpdateComponent ops for all fields to preserve full state
        let ts = *entity.transform.x.timestamp();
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
            ts,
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

fn apply_operation(scene: &mut Scene, op: &Operation, sender: u64) {
    match op {
        Operation::AddEntity {
            entity_id,
            components,
        } => {
            let clock = HLC::new(sender);
            let mut entity = Entity::new(components.name.clone().unwrap_or_default(), clock);
            if let Some(x) = components.x {
                entity.transform.x.set(x, clock);
            }
            if let Some(y) = components.y {
                entity.transform.y.set(y, clock);
            }
            if let Some(ref shape) = components.shape {
                entity.visual.shape.set(shape.clone(), clock);
            }
            if let Some(ref color) = components.color {
                entity.visual.color.set(color.clone(), clock);
            }
            scene.insert(*entity_id, entity, clock);
        }
        Operation::RemoveEntity { entity_id } => {
            let clock = HLC::new(sender);
            scene.remove(entity_id, clock);
        }
        Operation::UpdateComponent {
            entity_id,
            component,
            timestamp,
        } => {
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
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind server address");
    axum::serve(listener, app)
        .await
        .expect("server terminated unexpectedly");
}
