//! MessagePack binary codec for protocol messages.
//!
//! Uses `rmp-serde` for compact, efficient serialization suitable
//! for real-time WebSocket communication.

use crate::message::Message;

/// Errors that can occur during encoding/decoding.
#[derive(Debug, thiserror::Error)]
pub enum CodecError {
    #[error("encoding failed: {0}")]
    Encode(#[from] rmp_serde::encode::Error),
    #[error("decoding failed: {0}")]
    Decode(#[from] rmp_serde::decode::Error),
}

/// Encode a message to MessagePack binary format.
pub fn encode(msg: &Message) -> Result<Vec<u8>, CodecError> {
    Ok(rmp_serde::to_vec(msg)?)
}

/// Decode a message from MessagePack binary format.
pub fn decode(data: &[u8]) -> Result<Message, CodecError> {
    Ok(rmp_serde::from_slice(data)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crdt_core::Operation;
    use std::collections::HashMap;

    #[test]
    fn test_roundtrip_sync_request() {
        let mut sv = HashMap::new();
        sv.insert(1u64, 42u64);
        sv.insert(2, 10);
        let msg = Message::SyncRequest {
            state_vector: sv.clone(),
        };
        let bytes = encode(&msg).unwrap();
        let decoded = decode(&bytes).unwrap();
        match decoded {
            Message::SyncRequest { state_vector } => {
                assert_eq!(state_vector, sv);
            }
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn test_roundtrip_sync_response() {
        let msg = Message::SyncResponse { ops: vec![] };
        let bytes = encode(&msg).unwrap();
        let decoded = decode(&bytes).unwrap();
        match decoded {
            Message::SyncResponse { ops } => assert!(ops.is_empty()),
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn test_roundtrip_op_broadcast() {
        let entity_id = uuid::Uuid::new_v4();
        let ts = crdt_core::HLC::with_time(42, 100);
        let msg = Message::OpBroadcast {
            op: Operation::RemoveEntity {
                entity_id,
                timestamp: Some(ts),
            },
            sender: 42,
        };
        let bytes = encode(&msg).unwrap();
        let decoded = decode(&bytes).unwrap();
        match decoded {
            Message::OpBroadcast { op, sender } => {
                assert_eq!(sender, 42);
                match op {
                    Operation::RemoveEntity {
                        entity_id: id,
                        timestamp,
                    } => {
                        assert_eq!(id, entity_id);
                        assert_eq!(timestamp, Some(ts));
                    }
                    _ => panic!("wrong op variant"),
                }
            }
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn test_roundtrip_presence() {
        let msg = Message::Presence {
            replica_id: 7,
            cursor: Some((1.5, 2.5)),
            name: "Alice".into(),
        };
        let bytes = encode(&msg).unwrap();
        let decoded = decode(&bytes).unwrap();
        match decoded {
            Message::Presence {
                replica_id,
                cursor,
                name,
            } => {
                assert_eq!(replica_id, 7);
                assert_eq!(cursor, Some((1.5, 2.5)));
                assert_eq!(name, "Alice");
            }
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn test_decode_invalid_data() {
        let result = decode(&[0xff, 0x00, 0x01]);
        assert!(result.is_err());
    }
}
