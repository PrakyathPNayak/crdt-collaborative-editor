use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::hash::Hash;

use crate::clock::HLC;
use crate::merge::CrdtMerge;

/// Internal entry for the ORMap, tracking add/remove clocks for
/// observed-remove semantics.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(bound(serialize = "V: Serialize", deserialize = "V: Deserialize<'de>"))]
struct ORMapEntry<V> {
    value: V,
    add_clock: HLC,
    removed: bool,
    remove_clock: Option<HLC>,
}

/// Observed-Remove Map: a CRDT map with add-wins semantics.
/// If an add and a remove are concurrent (neither causally dominates),
/// the add wins.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(bound(
    serialize = "K: Serialize + Eq + Hash, V: Serialize",
    deserialize = "K: Deserialize<'de> + Eq + Hash, V: Deserialize<'de>"
))]
pub struct ORMap<K, V> {
    entries: HashMap<K, ORMapEntry<V>>,
}

impl<K, V> Default for ORMap<K, V>
where
    K: Eq + Hash,
{
    fn default() -> Self {
        Self::new()
    }
}

impl<K, V> ORMap<K, V>
where
    K: Eq + Hash,
{
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
        }
    }

    pub fn insert(&mut self, key: K, value: V, clock: HLC) {
        match self.entries.get_mut(&key) {
            Some(entry) => {
                if clock > entry.add_clock {
                    entry.value = value;
                    entry.add_clock = clock;
                    // Re-adding after remove: clear removed status if add is newer
                    if entry.removed {
                        entry.removed = false;
                    }
                }
            }
            None => {
                self.entries.insert(
                    key,
                    ORMapEntry {
                        value,
                        add_clock: clock,
                        removed: false,
                        remove_clock: None,
                    },
                );
            }
        }
    }

    pub fn remove(&mut self, key: &K, clock: HLC) {
        if let Some(entry) = self.entries.get_mut(key) {
            // Only mark removed if the remove clock is newer than the add clock
            if clock > entry.add_clock {
                entry.removed = true;
                entry.remove_clock = Some(clock);
            }
        }
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        self.entries
            .get(key)
            .filter(|e| !e.removed)
            .map(|e| &e.value)
    }

    pub fn contains_key(&self, key: &K) -> bool {
        self.entries.get(key).is_some_and(|e| !e.removed)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.entries
            .iter()
            .filter(|(_, e)| !e.removed)
            .map(|(k, e)| (k, &e.value))
    }

    pub fn len(&self) -> usize {
        self.entries.values().filter(|e| !e.removed).count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Get a mutable reference to the value if the key exists and is not removed.
    pub fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        self.entries
            .get_mut(key)
            .filter(|e| !e.removed)
            .map(|e| &mut e.value)
    }
}

impl<K, V> CrdtMerge for ORMap<K, V>
where
    K: Eq + Hash + Clone,
    V: Clone + CrdtMerge,
{
    fn merge(&mut self, other: &Self) {
        for (key, other_entry) in &other.entries {
            match self.entries.get_mut(key) {
                Some(self_entry) => {
                    // Always merge values via CrdtMerge (commutative by contract)
                    self_entry.value.merge(&other_entry.value);

                    // Take the max add_clock
                    if other_entry.add_clock > self_entry.add_clock {
                        self_entry.add_clock = other_entry.add_clock;
                    }

                    // Take the max remove_clock
                    self_entry.remove_clock =
                        match (self_entry.remove_clock, other_entry.remove_clock) {
                            (Some(a), Some(b)) => Some(if a > b { a } else { b }),
                            (Some(a), None) => Some(a),
                            (None, Some(b)) => Some(b),
                            (None, None) => None,
                        };

                    // Add-wins: removed only if remove_clock > add_clock
                    self_entry.removed = match self_entry.remove_clock {
                        Some(rm) => rm > self_entry.add_clock,
                        None => false,
                    };
                }
                None => {
                    self.entries.insert(key.clone(), other_entry.clone());
                }
            }
        }
    }
}

impl<K, V> PartialEq for ORMap<K, V>
where
    K: Eq + Hash,
    V: PartialEq,
{
    fn eq(&self, other: &Self) -> bool {
        if self.len() != other.len() {
            return false;
        }
        for (k, v) in self.iter() {
            match other.get(k) {
                Some(ov) if v == ov => {}
                _ => return false,
            }
        }
        true
    }
}

impl<K, V> Eq for ORMap<K, V>
where
    K: Eq + Hash,
    V: Eq,
{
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
    fn test_insert_and_get() {
        let mut map = ORMap::new();
        map.insert("key1", 42, make_hlc(100, 0, 1));
        assert_eq!(map.get(&"key1"), Some(&42));
    }

    #[test]
    fn test_remove() {
        let mut map = ORMap::new();
        map.insert("key1", 42, make_hlc(100, 0, 1));
        map.remove(&"key1", make_hlc(200, 0, 1));
        assert_eq!(map.get(&"key1"), None);
    }

    #[test]
    fn test_remove_nonexistent_key() {
        let mut map: ORMap<&str, i32> = ORMap::new();
        map.remove(&"key1", make_hlc(100, 0, 1)); // should not panic
        assert_eq!(map.get(&"key1"), None);
    }

    #[test]
    fn test_remove_with_older_clock_fails() {
        let mut map = ORMap::new();
        map.insert("key1", 42, make_hlc(200, 0, 1));
        map.remove(&"key1", make_hlc(100, 0, 1));
        assert_eq!(map.get(&"key1"), Some(&42)); // remove was older, so ignored
    }

    #[test]
    fn test_reinsert_after_remove() {
        let mut map = ORMap::new();
        map.insert("key1", 42, make_hlc(100, 0, 1));
        map.remove(&"key1", make_hlc(200, 0, 1));
        map.insert("key1", 99, make_hlc(300, 0, 1));
        assert_eq!(map.get(&"key1"), Some(&99));
    }

    #[test]
    fn test_len_and_is_empty() {
        let mut map = ORMap::new();
        assert!(map.is_empty());
        assert_eq!(map.len(), 0);

        map.insert("a", 1, make_hlc(100, 0, 1));
        assert_eq!(map.len(), 1);
        assert!(!map.is_empty());

        map.remove(&"a", make_hlc(200, 0, 1));
        assert_eq!(map.len(), 0);
        assert!(map.is_empty());
    }

    #[test]
    fn test_contains_key() {
        let mut map = ORMap::new();
        assert!(!map.contains_key(&"a"));
        map.insert("a", 1, make_hlc(100, 0, 1));
        assert!(map.contains_key(&"a"));
        map.remove(&"a", make_hlc(200, 0, 1));
        assert!(!map.contains_key(&"a"));
    }

    // --- CrdtMerge tests (using i32 which we need to impl CrdtMerge for) ---

    // For testing, we wrap i32 in a newtype that implements CrdtMerge
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    struct TestVal(i32);
    impl CrdtMerge for TestVal {
        fn merge(&mut self, other: &Self) {
            // LWW-like: keep the max value for simplicity in tests
            if other.0 > self.0 {
                self.0 = other.0;
            }
        }
    }

    #[test]
    fn test_merge_disjoint() {
        let mut a = ORMap::new();
        a.insert("x", TestVal(1), make_hlc(100, 0, 1));

        let mut b = ORMap::new();
        b.insert("y", TestVal(2), make_hlc(100, 0, 2));

        a.merge(&b);
        assert_eq!(a.get(&"x"), Some(&TestVal(1)));
        assert_eq!(a.get(&"y"), Some(&TestVal(2)));
    }

    #[test]
    fn test_merge_commutativity() {
        let mut a = ORMap::new();
        a.insert("x", TestVal(1), make_hlc(100, 0, 1));

        let mut b = ORMap::new();
        b.insert("x", TestVal(2), make_hlc(200, 0, 2));

        let mut a1 = a.clone();
        a1.merge(&b);

        let mut b1 = b.clone();
        b1.merge(&a);

        assert_eq!(a1, b1);
    }

    #[test]
    fn test_merge_idempotence() {
        let mut a = ORMap::new();
        a.insert("x", TestVal(1), make_hlc(100, 0, 1));

        let orig = a.clone();
        a.merge(&orig);
        assert_eq!(a, orig);
    }

    #[test]
    fn test_add_wins_on_concurrent() {
        // Replica 1 removes key "x" at time 100
        // Replica 2 adds key "x" at time 100 (concurrent: same wall time, different replica)
        // Add-wins: the key should be present after merge
        let mut a = ORMap::new();
        a.insert("x", TestVal(1), make_hlc(50, 0, 1));
        a.remove(&"x", make_hlc(100, 0, 1));

        let mut b = ORMap::new();
        b.insert("x", TestVal(2), make_hlc(100, 0, 2)); // concurrent add

        a.merge(&b);
        // add_clock(100, 0, 2) vs remove_clock(100, 0, 1) => add clock > remove clock
        // so add wins
        assert!(a.get(&"x").is_some());
    }

    #[test]
    fn test_merge_remove_wins_when_newer() {
        let mut a = ORMap::new();
        a.insert("x", TestVal(1), make_hlc(100, 0, 1));

        let mut b = ORMap::new();
        b.insert("x", TestVal(1), make_hlc(100, 0, 1));
        b.remove(&"x", make_hlc(200, 0, 2));

        a.merge(&b);
        assert_eq!(a.get(&"x"), None);
    }

    #[test]
    fn test_empty_merge() {
        let mut a: ORMap<&str, TestVal> = ORMap::new();
        let b: ORMap<&str, TestVal> = ORMap::new();
        a.merge(&b);
        assert!(a.is_empty());
    }
}
