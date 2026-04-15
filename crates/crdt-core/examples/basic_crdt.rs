//! Basic CRDT usage example.
//!
//! Demonstrates creating LWWRegisters and ORMaps, setting values, and merging.

use crdt_core::clock::HLC;
use crdt_core::lww_register::LWWRegister;
use crdt_core::merge::CrdtMerge;
use crdt_core::or_map::ORMap;

fn main() {
    // Create two LWWRegisters on different replicas
    let clock_r1 = HLC::with_time(1, 100);
    let clock_r2 = HLC::with_time(2, 200);

    let mut reg_a = LWWRegister::new("hello", clock_r1);
    let reg_b = LWWRegister::new("world", clock_r2);

    println!("Register A: {:?}", reg_a.get());
    println!("Register B: {:?}", reg_b.get());

    // Merge B into A — B wins because it has a higher timestamp
    reg_a.merge(&reg_b);
    println!("After merge: {:?}", reg_a.get());

    // Create an ORMap and add some entries
    let mut map: ORMap<String, LWWRegister<String>> = ORMap::new();

    let clock1 = HLC::with_time(1, 100);
    map.insert(
        "greeting".to_string(),
        LWWRegister::new("hello".to_string(), clock1),
        clock1,
    );

    let clock2 = HLC::with_time(1, 200);
    map.insert(
        "farewell".to_string(),
        LWWRegister::new("goodbye".to_string(), clock2),
        clock2,
    );

    println!("\nORMap contents:");
    for (key, value) in map.iter() {
        println!("  {} = {}", key, value.get());
    }
    println!("Map size: {}", map.len());

    // Remove an entry
    let clock3 = HLC::with_time(1, 300);
    map.remove(&"greeting".to_string(), clock3);
    println!("\nAfter removing 'greeting':");
    println!("Map size: {}", map.len());
    println!(
        "Contains 'greeting': {}",
        map.contains_key(&"greeting".to_string())
    );
}
