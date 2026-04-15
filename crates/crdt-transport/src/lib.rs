//! Wire protocol and codec for the CRDT collaborative editor.
//!
//! Provides the [`Message`] enum for client-server communication and
//! a MessagePack-based [`codec`] for compact binary serialization.

pub mod codec;
pub mod message;

pub use codec::{decode, encode, CodecError};
pub use message::Message;
