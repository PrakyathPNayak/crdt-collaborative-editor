//! Scene collaboration example.
//!
//! Shows building a collaborative scene with multiple replicas editing entities.

use crdt_core::clock::HLC;
use crdt_core::merge::CrdtMerge;
use crdt_core::scene_graph::{Entity, Scene};

fn main() {
    println!("=== Scene Collaboration Demo ===\n");

    let entity_id = uuid::Uuid::new_v4();

    // Replica 1 creates a scene with one entity
    let clock1 = HLC::with_time(1, 100);
    let mut scene_r1 = Scene::new();
    let entity = Entity::new("Player".to_string(), clock1);
    scene_r1.insert(entity_id, entity, clock1);

    // Replica 2 starts with the same scene
    let mut scene_r2 = scene_r1.clone();

    // Replica 1 moves the entity right
    let clock_move = HLC::with_time(1, 200);
    scene_r1
        .get_mut(&entity_id)
        .unwrap()
        .transform
        .x
        .set(100.0, clock_move);

    // Replica 2 moves the entity up (concurrent, different field)
    let clock_move2 = HLC::with_time(2, 200);
    scene_r2
        .get_mut(&entity_id)
        .unwrap()
        .transform
        .y
        .set(50.0, clock_move2);

    println!(
        "Replica 1 position: ({}, {})",
        scene_r1.get(&entity_id).unwrap().transform.x.get(),
        scene_r1.get(&entity_id).unwrap().transform.y.get()
    );
    println!(
        "Replica 2 position: ({}, {})",
        scene_r2.get(&entity_id).unwrap().transform.x.get(),
        scene_r2.get(&entity_id).unwrap().transform.y.get()
    );

    // Merge — both edits survive since they're on different fields
    scene_r1.merge(&scene_r2);

    println!(
        "\nAfter merge, Replica 1 position: ({}, {})",
        scene_r1.get(&entity_id).unwrap().transform.x.get(),
        scene_r1.get(&entity_id).unwrap().transform.y.get()
    );

    // Replica 2 also merges
    scene_r2.merge(&scene_r1);

    println!(
        "After merge, Replica 2 position: ({}, {})",
        scene_r2.get(&entity_id).unwrap().transform.x.get(),
        scene_r2.get(&entity_id).unwrap().transform.y.get()
    );

    println!("\nScenes converged: {}", scene_r1 == scene_r2);

    // Demonstrate entity removal
    let entity_id2 = uuid::Uuid::new_v4();
    let clock3 = HLC::with_time(1, 300);
    scene_r1.insert(
        entity_id2,
        Entity::new("Obstacle".to_string(), clock3),
        clock3,
    );

    let clock4 = HLC::with_time(1, 400);
    scene_r1.remove(&entity_id2, clock4);

    println!("\nScene has {} visible entities", scene_r1.len());
}
