//! Message types for the CRDT collaboration protocol.
//!
//! Defines four message variants covering state synchronization
//! ([`Message::SyncRequest`], [`Message::SyncResponse`]),
//! real-time operation broadcast ([`Message::OpBroadcast`]),
//! and presence awareness ([`Message::Presence`]).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crdt_core::{Operation, ReplicaId};

/// Messages exchanged between clients and the server over WebSocket.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Message {
    /// Client sends its state vector to request missing operations.
    SyncRequest {
        state_vector: HashMap<ReplicaId, u64>,
    },
    /// Server responds with operations the client is missing.
    SyncResponse { ops: Vec<Operation> },
    /// Broadcast a single operation to all peers in the room.
    OpBroadcast { op: Operation, sender: ReplicaId },
    /// Presence information for cursor sharing and awareness.
    Presence {
        replica_id: ReplicaId,
        cursor: Option<(f64, f64)>,
        name: String,
    },
}
