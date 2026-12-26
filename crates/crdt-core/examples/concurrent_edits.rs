//! Concurrent edits example.
//!
//! Shows two replicas making concurrent edits and converging via CRDT merge.

use crdt_core::clock::HLC;
use crdt_core::lww_register::LWWRegister;
use crdt_core::merge::CrdtMerge;
use crdt_core::or_map::ORMap;

fn main() {
    println!("=== Concurrent Edits Demo ===\n");

    // Two replicas start with the same state
    let init_clock = HLC::with_time(1, 100);
    let mut replica_a: ORMap<String, LWWRegister<String>> = ORMap::new();
    replica_a.insert(
        "title".to_string(),
        LWWRegister::new("Original Title".to_string(), init_clock),
        init_clock,
    );

    let mut replica_b = replica_a.clone();

    // Replica A updates the title at time 200
    let clock_a = HLC::with_time(1, 200);
    replica_a
        .get_mut(&"title".to_string())
        .unwrap()
        .set("Title from Replica A".to_string(), clock_a);

    // Replica B updates the same title at time 200 (concurrent!) with higher replica ID
    let clock_b = HLC::with_time(2, 200);
    replica_b
        .get_mut(&"title".to_string())
        .unwrap()
        .set("Title from Replica B".to_string(), clock_b);

    println!(
        "Replica A sees: {}",
        replica_a.get(&"title".to_string()).unwrap().get()
    );
    println!(
        "Replica B sees: {}",
        replica_b.get(&"title".to_string()).unwrap().get()
    );

    // Merge in both directions — they should converge
    let mut a_merged = replica_a.clone();
    a_merged.merge(&replica_b);

    let mut b_merged = replica_b.clone();
    b_merged.merge(&replica_a);

    println!("\nAfter merging:");
    println!(
        "A sees: {}",
        a_merged.get(&"title".to_string()).unwrap().get()
    );
    println!(
        "B sees: {}",
        b_merged.get(&"title".to_string()).unwrap().get()
    );
    println!("Converged: {}", a_merged == b_merged);

    // Demonstrate add-wins semantics
    println!("\n=== Add-Wins Demo ===\n");

    let init = HLC::with_time(1, 50);
    let mut r1: ORMap<String, LWWRegister<i32>> = ORMap::new();
    r1.insert("item".to_string(), LWWRegister::new(42, init), init);
    let mut r2 = r1.clone();

    // R1 removes the item
    let rm_clock = HLC::with_time(1, 100);
    r1.remove(&"item".to_string(), rm_clock);

    // R2 concurrently re-adds/updates the item (higher replica ID wins tiebreak)
    let add_clock = HLC::with_time(2, 100);
    r2.insert(
        "item".to_string(),
        LWWRegister::new(99, add_clock),
        add_clock,
    );

    println!("R1 has 'item': {}", r1.contains_key(&"item".to_string()));
    println!("R2 has 'item': {}", r2.contains_key(&"item".to_string()));

    r1.merge(&r2);
    assert!(r1.contains_key(&"item".to_string()));
    assert_eq!(*r1.get(&"item".to_string()).unwrap().get(), 99);
    println!(
        "After merge, R1 has 'item': {} (value = {}, add wins!)",
        r1.contains_key(&"item".to_string()),
        r1.get(&"item".to_string()).unwrap().get()
    );
}
