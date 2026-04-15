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

/// Helper to extract visible entries as a sorted vec for comparison.
fn visible_entries(map: &ORMap<u8, MergeI64>) -> Vec<(u8, MergeI64)> {
    let mut entries: Vec<_> = map.iter().map(|(k, v)| (*k, v.clone())).collect();
    entries.sort_by_key(|(k, _)| *k);
    entries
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
}
