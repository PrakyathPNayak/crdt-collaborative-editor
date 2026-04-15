//! Last-Writer-Wins Register (LWWRegister) CRDT.
//!
//! A register that resolves concurrent writes by keeping the value
//! with the highest HLC timestamp. Provides strong eventual consistency
//! with deterministic conflict resolution.

use serde::{Deserialize, Serialize};

use crate::clock::HLC;
use crate::merge::CrdtMerge;

/// Last-Writer-Wins Register: a CRDT that resolves conflicts by keeping
/// the value with the highest timestamp.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LWWRegister<T> {
    value: T,
    timestamp: HLC,
}

impl<T> LWWRegister<T> {
    pub fn new(value: T, timestamp: HLC) -> Self {
        Self { value, timestamp }
    }

    /// Update the value only if the provided timestamp is strictly greater.
    pub fn set(&mut self, value: T, timestamp: HLC) {
        if timestamp > self.timestamp {
            self.value = value;
            self.timestamp = timestamp;
        }
    }

    pub fn get(&self) -> &T {
        &self.value
    }

    pub fn timestamp(&self) -> &HLC {
        &self.timestamp
    }
}

impl<T: PartialEq> PartialEq for LWWRegister<T> {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value && self.timestamp == other.timestamp
    }
}

impl<T: Eq> Eq for LWWRegister<T> {}

impl<T: Clone> CrdtMerge for LWWRegister<T> {
    fn merge(&mut self, other: &Self) {
        if other.timestamp > self.timestamp {
            self.value = other.value.clone();
            self.timestamp = other.timestamp;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_hlc(wall_time: u64, counter: u32, replica_id: u64) -> HLC {
        HLC {
            wall_time,
            counter,
            replica_id,
        }
    }

    #[test]
    fn test_new_and_get() {
        let reg = LWWRegister::new(42, make_hlc(100, 0, 1));
        assert_eq!(*reg.get(), 42);
    }

    #[test]
    fn test_set_with_newer_timestamp() {
        let mut reg = LWWRegister::new(1, make_hlc(100, 0, 1));
        reg.set(2, make_hlc(200, 0, 1));
        assert_eq!(*reg.get(), 2);
    }

    #[test]
    fn test_set_with_older_timestamp_is_ignored() {
        let mut reg = LWWRegister::new(1, make_hlc(200, 0, 1));
        reg.set(2, make_hlc(100, 0, 1));
        assert_eq!(*reg.get(), 1);
    }

    #[test]
    fn test_set_with_equal_timestamp_is_ignored() {
        let mut reg = LWWRegister::new(1, make_hlc(100, 0, 1));
        reg.set(2, make_hlc(100, 0, 1));
        assert_eq!(*reg.get(), 1);
    }

    #[test]
    fn test_merge_newer_wins() {
        let mut a = LWWRegister::new(1, make_hlc(100, 0, 1));
        let b = LWWRegister::new(2, make_hlc(200, 0, 2));
        a.merge(&b);
        assert_eq!(*a.get(), 2);
    }

    #[test]
    fn test_merge_older_ignored() {
        let mut a = LWWRegister::new(1, make_hlc(200, 0, 1));
        let b = LWWRegister::new(2, make_hlc(100, 0, 2));
        a.merge(&b);
        assert_eq!(*a.get(), 1);
    }

    #[test]
    fn test_merge_commutativity() {
        let a_orig = LWWRegister::new(1, make_hlc(100, 0, 1));
        let b_orig = LWWRegister::new(2, make_hlc(200, 0, 2));

        let mut a = a_orig.clone();
        a.merge(&b_orig);

        let mut b = b_orig.clone();
        b.merge(&a_orig);

        assert_eq!(*a.get(), *b.get());
    }

    #[test]
    fn test_merge_idempotence() {
        let orig = LWWRegister::new(42, make_hlc(100, 0, 1));
        let mut a = orig.clone();
        a.merge(&orig);
        assert_eq!(*a.get(), *orig.get());
        assert_eq!(a.timestamp(), orig.timestamp());
    }

    #[test]
    fn test_concurrent_ops_higher_replica_wins() {
        // Same wall_time and counter, different replica_id
        let mut a = LWWRegister::new(1, make_hlc(100, 0, 1));
        let b = LWWRegister::new(2, make_hlc(100, 0, 2));
        a.merge(&b);
        assert_eq!(*a.get(), 2); // replica_id 2 > 1
    }
}
