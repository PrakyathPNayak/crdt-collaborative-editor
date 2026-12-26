use crdt_core::clock::HLC;
use crdt_core::lww_register::LWWRegister;
use crdt_core::merge::CrdtMerge;
use crdt_core::or_map::ORMap;
use proptest::prelude::*;
use serde::{Deserialize, Serialize};

// ── Strategies ─────────────────────────────────────────────────

fn arb_hlc() -> impl Strategy<Value = HLC> {
    (1..1000u64, 0..100u32, 1..10u64).prop_map(|(wt, c, r)| HLC {
        wall_time: wt,
        counter: c,
        replica_id: r,
    })
}

fn arb_lww_register() -> impl Strategy<Value = LWWRegister<i64>> {
    (any::<i64>(), arb_hlc()).prop_map(|(val, ts)| LWWRegister::new(val, ts))
}

// A simple CrdtMerge wrapper for testing ORMap
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct MergeI64(i64);
impl CrdtMerge for MergeI64 {
    fn merge(&mut self, other: &Self) {
        if other.0 > self.0 {
            self.0 = other.0;
        }
    }
}

// ── LWWRegister properties ────────────────────────────────────

proptest! {
    #[test]
    fn lww_merge_commutative(a in arb_lww_register(), b in arb_lww_register()) {
        let mut ab = a.clone();
        ab.merge(&b);

        let mut ba = b.clone();
        ba.merge(&a);

        prop_assert_eq!(*ab.get(), *ba.get());
    }

    #[test]
    fn lww_merge_idempotent(a in arb_lww_register()) {
        let orig = a.clone();
        let mut merged = a.clone();
        merged.merge(&orig);
        prop_assert_eq!(*merged.get(), *orig.get());
    }

    #[test]
    fn lww_merge_associative(
        a in arb_lww_register(),
        b in arb_lww_register(),
        c in arb_lww_register(),
    ) {
        // (a merge b) merge c
        let mut ab_c = a.clone();
        ab_c.merge(&b);
        ab_c.merge(&c);

        // a merge (b merge c)
        let mut bc = b.clone();
        bc.merge(&c);
        let mut a_bc = a.clone();
        a_bc.merge(&bc);

        prop_assert_eq!(*ab_c.get(), *a_bc.get());
    }
}

// ── HLC ordering properties ──────────────────────────────────

proptest! {
    #[test]
    fn hlc_total_order_antisymmetric(a in arb_hlc(), b in arb_hlc()) {
        if a <= b && b <= a {
            prop_assert_eq!(a, b);
        }
    }

    #[test]
    fn hlc_total_order_transitive(a in arb_hlc(), b in arb_hlc(), c in arb_hlc()) {
        if a <= b && b <= c {
            prop_assert!(a <= c);
        }
    }
}

// ── ORMap properties ──────────────────────────────────────────

fn arb_ormap() -> impl Strategy<Value = ORMap<u8, MergeI64>> {
    prop::collection::vec((0..5u8, any::<i64>(), arb_hlc()), 0..5).prop_map(|entries| {
        let mut map = ORMap::new();
        for (k, v, clock) in entries {
            map.insert(k, MergeI64(v), clock);
        }
        map
    })
}

#[derive(Debug, Clone)]
enum MapOp {
    Insert(u8, i64, HLC),
    Remove(u8, HLC),
}

fn arb_map_op() -> impl Strategy<Value = MapOp> {
    prop_oneof![
        (0..5u8, any::<i64>(), arb_hlc()).prop_map(|(k, v, c)| MapOp::Insert(k, v, c)),
        (0..5u8, arb_hlc()).prop_map(|(k, c)| MapOp::Remove(k, c)),
    ]
}

fn arb_ormap_with_removes() -> impl Strategy<Value = ORMap<u8, MergeI64>> {
    prop::collection::vec(arb_map_op(), 0..12).prop_map(|ops| {
        let mut map = ORMap::new();
        for op in ops {
            match op {
                MapOp::Insert(k, v, clock) => map.insert(k, MergeI64(v), clock),
                MapOp::Remove(k, clock) => map.remove(&k, clock),
            }
        }
        map
    })
}

/// Helper to extract visible entries as a sorted vec for comparison.
fn visible_entries(map: &ORMap<u8, MergeI64>) -> Vec<(u8, MergeI64)> {
    let mut entries: Vec<_> = map.iter().map(|(k, v)| (*k, v.clone())).collect();
    entries.sort_by_key(|(k, _)| *k);
    entries
}

/// Helper to extract visible keys as a sorted vec for comparison.
fn visible_keys(map: &ORMap<u8, MergeI64>) -> Vec<u8> {
    let mut keys: Vec<_> = map.iter().map(|(k, _)| *k).collect();
    keys.sort_unstable();
    keys
}

proptest! {
    #[test]
    fn ormap_merge_commutative(a in arb_ormap(), b in arb_ormap()) {
        let mut ab = a.clone();
        ab.merge(&b);

        let mut ba = b.clone();
        ba.merge(&a);

        prop_assert_eq!(ab, ba);
    }

    #[test]
    fn ormap_merge_idempotent(a in arb_ormap()) {
        let orig = a.clone();
        let mut merged = a.clone();
        merged.merge(&orig);
        prop_assert_eq!(merged, orig);
    }

    #[test]
    fn ormap_merge_associative(
        a in arb_ormap(),
        b in arb_ormap(),
        c in arb_ormap(),
    ) {
        // (a merge b) merge c
        let mut ab_c = a.clone();
        ab_c.merge(&b);
        ab_c.merge(&c);

        // a merge (b merge c)
        let mut bc = b.clone();
        bc.merge(&c);
        let mut a_bc = a.clone();
        a_bc.merge(&bc);

        prop_assert_eq!(visible_entries(&ab_c), visible_entries(&a_bc));
    }

    #[test]
    fn ormap_merge_commutative_with_removes(
        a in arb_ormap_with_removes(),
        b in arb_ormap_with_removes(),
    ) {
        let mut ab = a.clone();
        ab.merge(&b);

        let mut ba = b.clone();
        ba.merge(&a);

        prop_assert_eq!(ab.len(), ab.iter().count());
        prop_assert_eq!(ba.len(), ba.iter().count());
        prop_assert_eq!(ab, ba);
    }

    #[test]
    fn ormap_merge_idempotent_with_removes(a in arb_ormap_with_removes()) {
        let orig = a.clone();
        let mut merged = a.clone();
        merged.merge(&orig);
        prop_assert_eq!(merged.len(), merged.iter().count());
        prop_assert_eq!(merged, orig);
    }

    #[test]
    fn ormap_merge_associative_keys_with_removes(
        a in arb_ormap_with_removes(),
        b in arb_ormap_with_removes(),
        c in arb_ormap_with_removes(),
    ) {
        let mut ab_c = a.clone();
        ab_c.merge(&b);
        ab_c.merge(&c);

        let mut bc = b.clone();
        bc.merge(&c);
        let mut a_bc = a.clone();
        a_bc.merge(&bc);

        prop_assert_eq!(ab_c.len(), ab_c.iter().count());
        prop_assert_eq!(a_bc.len(), a_bc.iter().count());
        prop_assert_eq!(visible_keys(&ab_c), visible_keys(&a_bc));
    }

    #[test]
    fn ormap_out_of_order_insert_respects_remove_clock(
        k in 0..5u8,
        v_init in any::<i64>(),
        v_late in any::<i64>(),
        t0 in 1..100u64,
        d1 in 1..100u64,
        d2 in 1..100u64,
        r1 in 1..10u64,
        r2 in 1..10u64,
    ) {
        let add_clock = HLC { wall_time: t0, counter: 0, replica_id: r1 };
        let late_add_clock = HLC { wall_time: t0 + d1, counter: 0, replica_id: r2 };
        let remove_clock = HLC { wall_time: t0 + d1 + d2, counter: 0, replica_id: r1 };

        let mut map = ORMap::new();
        map.insert(k, MergeI64(v_init), add_clock);
        map.remove(&k, remove_clock);
        map.insert(k, MergeI64(v_late), late_add_clock);

        prop_assert_eq!(map.get(&k), None);
        prop_assert!(!map.contains_key(&k));
        prop_assert_eq!(map.len(), 0);
        prop_assert_eq!(map.iter().count(), 0);
    }

    #[test]
    fn ormap_readd_not_contaminated_by_tombstone(
        k in 0..5u8,
        v_old in any::<i64>(),
        v_new in any::<i64>(),
        t0 in 1..100u64,
        d1 in 1..100u64,
        d2 in 1..100u64,
        r1 in 1..10u64,
        r2 in 1..10u64,
    ) {
        let add_old = HLC { wall_time: t0, counter: 0, replica_id: r1 };
        let rm_clock = HLC { wall_time: t0 + d1, counter: 0, replica_id: r1 };
        let add_new = HLC { wall_time: t0 + d1 + d2, counter: 0, replica_id: r2 };

        let mut tombstoned = ORMap::new();
        tombstoned.insert(k, MergeI64(v_old), add_old);
        tombstoned.remove(&k, rm_clock);

        let mut readded = ORMap::new();
        readded.insert(k, MergeI64(v_new), add_new);

        let mut ab = tombstoned.clone();
        ab.merge(&readded);
        let mut ba = readded.clone();
        ba.merge(&tombstoned);

        prop_assert_eq!(ab.get(&k), Some(&MergeI64(v_new)));
        prop_assert_eq!(ba.get(&k), Some(&MergeI64(v_new)));
        prop_assert_eq!(ab.len(), 1);
        prop_assert_eq!(ba.len(), 1);
    }
}
