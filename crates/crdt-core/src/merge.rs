//! The core merge trait for state-based CRDTs.
//!
//! All CRDT types in this crate implement [`CrdtMerge`], which guarantees
//! three essential properties for strong eventual consistency:
//! commutativity, associativity, and idempotence.

/// Trait for CRDT state-based merge. Implementations must satisfy:
/// - Commutativity: merge(a, b) == merge(b, a)
/// - Associativity: merge(merge(a, b), c) == merge(a, merge(b, c))
/// - Idempotence: merge(a, a) == a
pub trait CrdtMerge {
    fn merge(&mut self, other: &Self);
}
