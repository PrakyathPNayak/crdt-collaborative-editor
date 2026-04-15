//! Core CRDT data structures for the collaborative editor.
//!
//! This crate provides the foundational conflict-free replicated data types:
//! - [`HLC`]: Hybrid Logical Clock for globally unique, causally ordered timestamps
//! - [`LWWRegister`]: Last-Writer-Wins register for individual values
//! - [`ORMap`]: Observed-Remove Map with add-wins semantics
//! - [`Scene`]: Collaborative scene graph composing the above primitives
//!
//! All CRDT types implement the [`CrdtMerge`] trait, guaranteeing
//! commutativity, associativity, and idempotence.

pub mod clock;
pub mod lww_register;
pub mod merge;
pub mod operation;
pub mod or_map;
pub mod scene_graph;

pub use clock::{OpId, ReplicaId, HLC};
pub use lww_register::LWWRegister;
pub use merge::CrdtMerge;
pub use operation::{ComponentUpdate, EntityId, Operation, Shape};
pub use or_map::ORMap;
pub use scene_graph::{Entity, EntityComponents, Meta, Physics, Scene, Transform, Visual};
