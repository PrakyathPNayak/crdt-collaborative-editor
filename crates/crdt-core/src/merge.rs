/// Trait for CRDT state-based merge. Implementations must satisfy:
/// - Commutativity: merge(a, b) == merge(b, a)
/// - Associativity: merge(merge(a, b), c) == merge(a, merge(b, c))
/// - Idempotence: merge(a, a) == a
pub trait CrdtMerge {
    fn merge(&mut self, other: &Self);
}
