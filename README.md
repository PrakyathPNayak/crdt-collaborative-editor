# CRDT Collaborative Editor

[![CI](https://github.com/PrakyathPNayak/crdt-collaborative-editor/actions/workflows/ci.yml/badge.svg)](https://github.com/PrakyathPNayak/crdt-collaborative-editor/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)

A real-time collaborative scene editor built on Conflict-Free Replicated Data Types (CRDTs).
Multiple users can simultaneously edit a shared 2D scene with automatic conflict resolution—no central coordination required.

## Quick Start

```bash
# Build the entire workspace
cargo build --workspace

# Run all tests
cargo test --workspace

# Start the collaboration server
cargo run -p crdt-server
# Server listens on http://localhost:8080 by default

# Run the full check suite
./scripts/check_all.sh

# Run examples
cargo run --example basic_crdt -p crdt-core
cargo run --example concurrent_edits -p crdt-core
cargo run --example scene_collaboration -p crdt-core
```

## Architecture

The project is organized as a Cargo workspace with three crates:

| Crate | Type | Purpose |
|-------|------|---------|
| `crdt-core` | Library | CRDT data structures (HLC, LWWRegister, ORMap, Scene Graph) |
| `crdt-transport` | Library | Message types and MessagePack codec |
| `crdt-server` | Binary | Axum WebSocket server for room-based collaboration |

### Data Flow

```
┌─────────────┐         ┌──────────────────┐         ┌─────────────┐
│   Client A  │◀──ws──▶│      Server      │◀──ws──▶│   Client B  │
│             │         │                  │         │             │
│ Local Scene │         │  Room State      │         │ Local Scene │
│   (CRDT)   │         │  (Merged CRDT)   │         │   (CRDT)   │
└─────────────┘         └──────────────────┘         └─────────────┘
      │                        │                           │
      ▼                        ▼                           ▼
  ORMap<UUID,           Applies ops &              ORMap<UUID,
   Entity>             broadcasts to peers          Entity>
```

1. Each client maintains a local CRDT scene graph
2. Operations are broadcast via WebSocket to the server
3. The server merges operations into the room state and relays to peers
4. New clients receive full state sync on join
5. CRDTs guarantee convergence regardless of message ordering

## CRDT Semantics

All data structures satisfy **Strong Eventual Consistency (SEC)**:

- **Commutativity**: `merge(A, B) = merge(B, A)` — order doesn't matter
- **Associativity**: `merge(merge(A, B), C) = merge(A, merge(B, C))` — grouping doesn't matter
- **Idempotence**: `merge(A, A) = A` — duplicates are harmless

### Conflict Resolution

| Level | Strategy | Example |
|-------|----------|---------|
| Entity add/remove | ORMap with add-wins | Concurrent add + remove → entity stays |
| Different fields | Independent LWWRegisters | User A moves X, User B moves Y → both apply |
| Same field | Highest HLC timestamp wins | User A sets color, User B sets color → higher timestamp wins |

## API Documentation

### crdt-core

- `HLC` — Hybrid Logical Clock with `tick()`, `update()`, `with_time()`
- `LWWRegister<T>` — Last-Writer-Wins register with `set()`, `get()`, `merge()`
- `ORMap<K, V>` — Observed-Remove Map with `insert()`, `remove()`, `get()`, `merge()`
- `Scene` = `ORMap<EntityId, Entity>` — The collaborative scene graph
- `Entity` — Transform, Physics, Visual, Meta component groups

### crdt-transport

- `Message` — `SyncRequest`, `SyncResponse`, `OpBroadcast`, `Presence`
- `encode()`/`decode()` — MessagePack binary serialization

### crdt-server

- `GET /health` — Health check
- `POST /rooms` — Create a collaboration room and return a fresh random per-room `token` (when `CRDT_AUTH_SECRET` is configured, requires `Authorization: Bearer <secret>` or `x-auth-secret: <secret>`)
- `GET /rooms/:id/ws` — WebSocket upgrade for real-time collaboration (requires the room token via `?token=<token>`, `Authorization: Bearer <token>`, or `x-room-token: <token>`; returns `404` if the room does not exist, `401` if missing, `403` if invalid)

#### Auth & Sync Behavior

- Per-room tokens are generated independently using cryptographic randomness (`Uuid::new_v4()`), never exposing `CRDT_AUTH_SECRET`. Token and secret checks use constant-time comparison.
- The server ignores client-supplied `sender` / `replica_id` values on `OpBroadcast` and `Presence` messages, overwriting them with the server-assigned `replica_id`, and does not echo broadcast messages back to the originating client.
- `Operation::AddEntity` and `Operation::RemoveEntity` carry an explicit optional `HLC` timestamp (`#[serde(default)]` for JSON backward compatibility) so the server and peers converge on identical timestamps; if a legacy client omits it, the server assigns a clock from that client's tracked `HLC` before broadcasting.
- `SyncResponse` (generated from room state on `SyncRequest`) preserves each entity's `add_clock` and every component field's original `HLC` timestamp so older timestamps are never clobbered.
- Rooms are automatically removed from memory when the last connected client disconnects.

## Performance Characteristics

- **ORMap.len()**: O(1) via cached visible count
- **ORMap.merge()**: O(n) where n = entries in the other map
- **LWWRegister.merge()**: O(1) — single timestamp comparison
- **Wire format**: MessagePack (compact binary, ~30% smaller than JSON)

## Configuration

| Variable | Default | Description |
|----------|---------|-------------|
| `CRDT_SERVER_PORT` | `8080` | Server listen port |
| `CRDT_AUTH_SECRET` | *(unset)* | Optional shared secret required on `POST /rooms` (`Authorization: Bearer` or `x-auth-secret`). When unset, room creation is open for local development. |

## Documentation

- [Architecture](docs/architecture.md) — Component descriptions and data flow
- [CRDT Design](docs/crdt-design.md) — Algorithm descriptions with correctness arguments
- [CRDT Semantics](docs/crdt-semantics.md) — Detailed merge semantics and conflict resolution
- [Known Issues](docs/known-issues.md) — Current limitations and fixed bugs
- [Examples](crates/crdt-core/examples/README.md) — Runnable examples
- [Contributing](CONTRIBUTING.md) — How to contribute
- [Changelog](CHANGELOG.md) — Version history

## License

This project is licensed under the MIT License — see the [LICENSE](LICENSE) file for details.
