# Architecture

## Overview

The CRDT Collaborative Editor is structured as a Cargo workspace containing three crates that separate concerns cleanly: core algorithms, network protocol, and server infrastructure.

## Components

### crdt-core

The foundational library containing all CRDT data structures:

- **Hybrid Logical Clock (HLC)**: Combines physical wall-clock time with a logical counter and replica identifier to produce globally unique, monotonically increasing timestamps. This is the backbone of conflict resolution.

- **LWWRegister\<T\>**: A Last-Writer-Wins register that stores a single value. Conflicts are resolved by comparing HLC timestamps—the write with the highest timestamp wins.

- **ORMap\<K, V\>**: An Observed-Remove Map with add-wins semantics. Each entry tracks both an add clock and a remove clock. When concurrent add and remove operations conflict, the add wins. Values must themselves implement `CrdtMerge` for recursive merging.

- **Scene Graph**: Composes the above primitives into a collaborative 2D scene. Each entity has Transform, Physics, Visual, and Meta components, all backed by LWWRegisters. The scene itself is an ORMap of entities.

- **CrdtMerge trait**: The common interface all CRDT types implement, guaranteeing commutativity, associativity, and idempotence.

### crdt-transport

Defines the wire protocol:

- **Message enum**: Four message types covering the sync protocol (SyncRequest/SyncResponse), real-time collaboration (OpBroadcast), and presence awareness (Presence).

- **Codec**: MessagePack-based binary serialization via `rmp-serde` for compact, efficient encoding.

### crdt-server

An Axum-based WebSocket server:

- **Room management**: In-memory HashMap of rooms, each containing a merged scene state and a tokio broadcast channel for fan-out.

- **Endpoints**:
  - `GET /health` — Health check
  - `POST /rooms` — Create a new collaboration room
  - `GET /rooms/:id/ws` — WebSocket upgrade for real-time collaboration

- **WebSocket handling**: Each client connection subscribes to the room's broadcast channel. Operations from one client are applied to the room state and relayed to all other clients.

## Data Flow

```
┌─────────┐         ┌─────────────┐         ┌─────────┐
│ Client A │◀──ws──▶│   Server    │◀──ws──▶│ Client B │
│          │        │             │         │          │
│ Scene    │        │ Room State  │         │ Scene    │
│ (CRDT)   │        │ (Merged)    │         │ (CRDT)   │
└─────────┘         └─────────────┘         └─────────┘
```

1. Client connects via WebSocket, sends a `SyncRequest` with its state vector
2. Server responds with a `SyncResponse` containing missing operations
3. Client applies operations locally and sends its own edits as `OpBroadcast`
4. Server merges each operation and relays to all room peers
5. Presence messages provide real-time cursor and identity awareness

## Convergence Guarantee

All CRDT types satisfy the strong eventual consistency contract:
- **Commutativity**: `merge(a, b) = merge(b, a)`
- **Associativity**: `merge(merge(a, b), c) = merge(a, merge(b, c))`
- **Idempotence**: `merge(a, a) = a`

These properties ensure that all replicas converge to the same state regardless of the order in which they receive operations.
