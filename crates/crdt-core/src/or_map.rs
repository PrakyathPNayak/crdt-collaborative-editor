//! Observed-Remove Map (ORMap) CRDT with add-wins semantics.
//!
//! Each entry tracks independent add and remove clocks. When concurrent
//! add and remove operations conflict, the add wins. Values must implement
//! [`CrdtMerge`] for recursive merging of nested CRDT state.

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
    /// Cached count of visible (non-removed) entries for O(1) len().
    visible_count: usize,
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
    /// Creates a new empty ORMap.
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
            visible_count: 0,
        }
    }

    /// Insert or update a key-value pair with the given clock.
    pub fn insert(&mut self, key: K, value: V, clock: HLC) {
        match self.entries.get_mut(&key) {
            Some(entry) => {
                if clock > entry.add_clock {
                    let was_removed = entry.removed;
                    entry.add_clock = clock;
                    let will_be_removed = entry.remove_clock.is_some_and(|rm| rm > clock);
                    if !will_be_removed {
                        entry.value = value;
                        entry.removed = false;
                        if was_removed {
                            self.visible_count += 1;
                        }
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
                self.visible_count += 1;
            }
        }
    }

    /// Remove a key if the clock is newer than the entry's add clock.
    pub fn remove(&mut self, key: &K, clock: HLC) {
        if let Some(entry) = self.entries.get_mut(key) {
            if clock > entry.add_clock {
                let is_newer = match entry.remove_clock {
                    None => true,
                    Some(rm) => clock > rm,
                };
                if is_newer {
                    entry.remove_clock = Some(clock);
                }
                if !entry.removed {
                    entry.removed = true;
                    self.visible_count -= 1;
                }
            }
        }
    }

    /// Get a reference to the value if the key exists and is visible.
    pub fn get(&self, key: &K) -> Option<&V> {
        self.entries
            .get(key)
            .filter(|e| !e.removed)
            .map(|e| &e.value)
    }

    /// Returns true if the key exists and is visible (not removed).
    pub fn contains_key(&self, key: &K) -> bool {
        self.entries.get(key).is_some_and(|e| !e.removed)
    }

    /// Returns an iterator over visible (key, value) pairs.
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.entries
            .iter()
            .filter(|(_, e)| !e.removed)
            .map(|(k, e)| (k, &e.value))
    }

    /// Returns an iterator over visible (key, value, add_clock) tuples.
    pub fn iter_with_clocks(&self) -> impl Iterator<Item = (&K, &V, HLC)> {
        self.entries
            .iter()
            .filter(|(_, e)| !e.removed)
            .map(|(k, e)| (k, &e.value, e.add_clock))
    }

    /// Returns the number of visible (non-removed) entries. O(1).
    pub fn len(&self) -> usize {
        self.visible_count
    }

    /// Returns true if there are no visible entries. O(1).
    pub fn is_empty(&self) -> bool {
        self.visible_count == 0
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
                    let was_removed = self_entry.removed;

                    // Determine final clocks first
                    let max_add = std::cmp::max(self_entry.add_clock, other_entry.add_clock);
                    let max_remove = match (self_entry.remove_clock, other_entry.remove_clock) {
                        (Some(a), Some(b)) => Some(std::cmp::max(a, b)),
                        (Some(a), None) => Some(a),
                        (None, Some(b)) => Some(b),
                        (None, None) => None,
                    };
                    let will_be_removed = max_remove.is_some_and(|rm| rm > max_add);

                    // Only merge/update values if entry will be visible after merge.
                    // Values whose add_clock was dominated by max_remove belong to
                    // a removed generation and must not contaminate a re-added entry.
                    if !will_be_removed {
                        let self_dominated = max_remove.is_some_and(|rm| rm > self_entry.add_clock);
                        let other_dominated =
                            max_remove.is_some_and(|rm| rm > other_entry.add_clock);
                        match (self_dominated, other_dominated) {
                            (true, false) => {
                                self_entry.value = other_entry.value.clone();
                            }
                            (false, true) => {
                                // Keep self_entry.value; other's value is stale.
                            }
                            _ => {
                                self_entry.value.merge(&other_entry.value);
                            }
                        }
                    }

                    self_entry.add_clock = max_add;
                    self_entry.remove_clock = max_remove;
                    self_entry.removed = will_be_removed;

                    // Update visible count
                    if was_removed && !will_be_removed {
                        self.visible_count += 1;
                    } else if !was_removed && will_be_removed {
                        self.visible_count -= 1;
                    }
                }
                None => {
                    if !other_entry.removed {
                        self.visible_count += 1;
                    }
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

    #[test]
    fn test_merge_does_not_merge_removed_entry_values() {
        use crate::lww_register::LWWRegister;

        let clock1 = HLC {
            wall_time: 100,
            counter: 0,
            replica_id: 1,
        };
        let clock2 = HLC {
            wall_time: 100,
            counter: 0,
            replica_id: 2,
        };
        let remove_clock = HLC {
            wall_time: 150,
            counter: 0,
            replica_id: 2,
        };

        let mut map_a: ORMap<String, LWWRegister<String>> = ORMap::new();
        map_a.insert(
            "key".to_string(),
            LWWRegister::new("live_value".to_string(), clock1),
            clock1,
        );

        let mut map_b: ORMap<String, LWWRegister<String>> = ORMap::new();
        map_b.insert(
            "key".to_string(),
            LWWRegister::new("removed_value".to_string(), clock2),
            clock2,
        );
        map_b.remove(&"key".to_string(), remove_clock);

        // After merge, key should be removed — its value should not contaminate map_a
        map_a.merge(&map_b);
        assert!(
            map_a.get(&"key".to_string()).is_none(),
            "removed entry should not be visible"
        );
    }

    #[test]
    fn test_merge_three_way() {
        let mut a = ORMap::new();
        a.insert("x", TestVal(1), make_hlc(100, 0, 1));

        let mut b = ORMap::new();
        b.insert("x", TestVal(2), make_hlc(200, 0, 2));

        let mut c = ORMap::new();
        c.insert("x", TestVal(3), make_hlc(300, 0, 3));

        // (a merge b) merge c
        let mut ab_c = a.clone();
        ab_c.merge(&b);
        ab_c.merge(&c);

        // a merge (b merge c)
        let mut bc = b.clone();
        bc.merge(&c);
        let mut a_bc = a.clone();
        a_bc.merge(&bc);

        assert_eq!(ab_c, a_bc);
    }

    #[test]
    fn test_concurrent_add_remove_different_replicas() {
        // Replica 1 adds at t=100, replica 2 removes at t=100
        // Since add_clock(100,0,1) and remove_clock(100,0,2): rm > add => removed
        // But if replica 2 adds at t=100 and replica 1 removes at t=100:
        // add_clock(100,0,2) and remove_clock(100,0,1): rm < add => visible (add-wins)
        let mut a = ORMap::new();
        a.insert("x", TestVal(10), make_hlc(50, 0, 1));

        let mut b = a.clone();
        // Replica 2 adds concurrently
        b.insert("x", TestVal(20), make_hlc(100, 0, 2));
        // Replica 1 removes concurrently
        a.remove(&"x", make_hlc(100, 0, 1));

        a.merge(&b);
        // add_clock = max(50,0,1, 100,0,2) = (100,0,2)
        // remove_clock = (100,0,1)
        // (100,0,1) < (100,0,2) => not removed => add wins
        assert!(a.get(&"x").is_some(), "add-wins on concurrent add/remove");
    }

    #[test]
    fn test_single_entry_merge() {
        let mut a = ORMap::new();
        a.insert("only", TestVal(42), make_hlc(100, 0, 1));

        let b = a.clone();
        a.merge(&b);
        assert_eq!(a.get(&"only"), Some(&TestVal(42)));
        assert_eq!(a.len(), 1);
    }

    #[test]
    fn test_same_key_different_values_merge() {
        let mut a = ORMap::new();
        a.insert("k", TestVal(10), make_hlc(100, 0, 1));

        let mut b = ORMap::new();
        b.insert("k", TestVal(20), make_hlc(100, 0, 2));

        a.merge(&b);
        // TestVal merge keeps max, and add_clock from replica 2 is higher
        assert_eq!(a.get(&"k"), Some(&TestVal(20)));
    }

    #[test]
    fn test_out_of_order_insert_respects_remove_clock() {
        let mut map = ORMap::new();
        map.insert("k", TestVal(1), make_hlc(10, 0, 1));
        map.remove(&"k", make_hlc(30, 0, 1));

        // Out-of-order insert between add_clock (10) and remove_clock (30) must stay removed.
        map.insert("k", TestVal(2), make_hlc(20, 0, 2));
        assert_eq!(map.get(&"k"), None);
        assert_eq!(map.len(), 0);
        assert!(!map.contains_key(&"k"));

        // Concurrent insert at equal clock with higher replica_id beats remove (add-wins).
        map.insert("k", TestVal(3), make_hlc(30, 0, 2));
        assert_eq!(map.get(&"k"), Some(&TestVal(3)));
        assert_eq!(map.len(), 1);
    }

    #[test]
    fn test_out_of_order_remove_does_not_regress_remove_clock() {
        let mut map = ORMap::new();
        map.insert("k", TestVal(1), make_hlc(10, 0, 1));
        map.remove(&"k", make_hlc(30, 0, 1));
        // Older remove arrives out of order; remove_clock must remain at 30.
        map.remove(&"k", make_hlc(20, 0, 2));

        // Insert at 25 is still older than remove_clock 30.
        map.insert("k", TestVal(2), make_hlc(25, 0, 1));
        assert_eq!(map.get(&"k"), None);
        assert_eq!(map.len(), 0);
    }

    #[test]
    fn test_merge_tombstoned_self_does_not_contaminate_readded_other() {
        let mut self_map = ORMap::new();
        self_map.insert("k", TestVal(999), make_hlc(10, 0, 1));
        self_map.remove(&"k", make_hlc(20, 0, 1));

        let mut other_map = ORMap::new();
        other_map.insert("k", TestVal(5), make_hlc(30, 0, 2));

        self_map.merge(&other_map);
        assert_eq!(self_map.get(&"k"), Some(&TestVal(5)));
        assert_eq!(self_map.len(), 1);
    }

    #[test]
    fn test_merge_stale_live_entry_does_not_contaminate_readded_entry() {
        // A has the old live value (add=10).
        let mut a = ORMap::new();
        a.insert("k", TestVal(999), make_hlc(10, 0, 1));

        // B removed it (rm=20).
        let mut b = a.clone();
        b.remove(&"k", make_hlc(20, 0, 1));

        // C re-added it with a smaller value (add=30).
        let mut c = ORMap::new();
        c.insert("k", TestVal(5), make_hlc(30, 0, 2));

        let mut ab_c = a.clone();
        ab_c.merge(&b);
        ab_c.merge(&c);

        let mut bc = b.clone();
        bc.merge(&c);
        let mut a_bc = a.clone();
        a_bc.merge(&bc);

        assert_eq!(ab_c.get(&"k"), Some(&TestVal(5)));
        assert_eq!(a_bc.get(&"k"), Some(&TestVal(5)));
        assert_eq!(ab_c, a_bc);
    }
}
