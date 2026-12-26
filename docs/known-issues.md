# Known Issues

## Current Limitations

### No Delta Sync
The current sync implementation sends the full scene state when a client
requests sync. For large scenes this is inefficient. A proper delta-sync
based on state vectors should be implemented.

### No Persistence
Room state is held entirely in memory. If the server restarts, all state is
lost. A persistence layer (e.g., writing scene snapshots to disk or a database)
is needed for production use.

### Authentication
`POST /rooms` optionally enforces `CRDT_AUTH_SECRET`, and `GET /rooms/:id/ws`
validates a random per-room capability token. This is suitable for development
only; production deployments should use JWT or OAuth.

### No Rate Limiting
The WebSocket server does not enforce rate limits on incoming messages. A
malicious client could flood the server with operations.

### No Message Size Limits
There are no limits on the size of incoming WebSocket messages. Large payloads
could cause memory issues.

### Broadcast Channel Capacity
The broadcast channel has a fixed capacity of 256 messages. Clients that fall
behind will have messages dropped (logged as "lagged" warnings).

### No Garbage Collection of Tombstones
Removed entries in the ORMap are kept as tombstones indefinitely. Over time
this could lead to memory growth. A tombstone garbage collection mechanism
should be added.

### Single-Server Architecture
The current design runs a single server instance. For horizontal scaling,
a distributed room management system with server-to-server sync would be
needed.

## Fixed Issues

### ORMap Merge SEC Violation (Fixed)
The original ORMap merge implementation merged values before checking removal
status, which could cause removed entry values to contaminate live entries.
This has been fixed by determining visibility first and only merging values
for entries that will be visible.

### Server Replica ID Bug (Fixed)
The server previously used `HLC::new(0)` for all operations, meaning all
server-generated timestamps had replica_id=0. This has been fixed to assign
unique replica IDs per client connection.
