# Examples

## basic_crdt

Demonstrates creating LWWRegisters and ORMaps, setting values, and merging state.

```bash
cargo run --example basic_crdt -p crdt-core
```

## concurrent_edits

Shows two replicas making concurrent edits and converging via CRDT merge.
Demonstrates add-wins semantics when an add and remove happen concurrently.

```bash
cargo run --example concurrent_edits -p crdt-core
```

## scene_collaboration

Shows building a collaborative scene with multiple replicas editing entities
concurrently. Demonstrates that edits to different fields of the same entity
both survive merge.

```bash
cargo run --example scene_collaboration -p crdt-core
```
