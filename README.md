# CRDT Collaborative Editor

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
Client A ──ws──▶ Server ──ws──▶ Client B
   │                │                │
   ▼                ▼                ▼
 Local CRDT    Merged State     Local CRDT
```

1. Each client maintains a local CRDT scene graph
2. Operations are broadcast via WebSocket to the server
3. The server merges operations into the room state and relays to peers
4. CRDTs guarantee convergence regardless of message ordering

## Configuration

| Variable | Default | Description |
|----------|---------|-------------|
| `CRDT_SERVER_PORT` | `8080` | Server listen port |
| `CRDT_AUTH_SECRET` | `dev-secret` | Shared secret for token generation |

## Documentation

- [Architecture](docs/architecture.md) — Component descriptions and data flow
- [CRDT Design](docs/crdt-design.md) — Algorithm descriptions with correctness arguments
