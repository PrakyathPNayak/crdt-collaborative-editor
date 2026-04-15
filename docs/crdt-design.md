# CRDT Design

This document describes the CRDT algorithms used in the collaborative editor, along with correctness arguments for each.

## Hybrid Logical Clock (HLC)

### Algorithm

The HLC combines a physical wall-clock timestamp (milliseconds since epoch) with a logical counter and a replica identifier:

```
HLC = (wall_time, counter, replica_id)
```

**Ordering**: HLCs are totally ordered by comparing `wall_time` first, then `counter`, then `replica_id`. This guarantees a unique winner for any pair of timestamps, even those generated at the same millisecond on different replicas.

**tick()**: Called before generating a local operation:
- If `now > wall_time`: set `wall_time = now`, `counter = 0`
- Otherwise: increment `counter`

**update(remote)**: Called when receiving a remote timestamp:
- Set `wall_time = max(now, local.wall_time, remote.wall_time)`
- Adjust `counter` based on which wall_time was largest

### Correctness

- **Monotonicity**: Both `tick()` and `update()` guarantee the HLC only moves forward.
- **Uniqueness**: The `replica_id` component ensures no two replicas can produce identical HLCs.
- **Causality**: If event A happens-before event B, then `HLC(A) < HLC(B)`.

## Last-Writer-Wins Register (LWWRegister)

### Algorithm

A register that stores a `(value, timestamp)` pair:

- **set(value, timestamp)**: Update only if `timestamp > current_timestamp`
- **merge(other)**: Keep the value with the higher timestamp

### Correctness

- **Commutativity**: `merge(a, b)` and `merge(b, a)` both select `max(a.timestamp, b.timestamp)`, producing the same result.
- **Idempotence**: `merge(a, a)` leaves `a` unchanged since no timestamp is strictly greater.
- **Associativity**: Selecting the maximum is associative: `max(max(a, b), c) = max(a, max(b, c))`.
- **Convergence**: All replicas that have seen the same set of writes will converge to the same value (the one with the highest timestamp).

## Observed-Remove Map (ORMap)

### Algorithm

Each entry in the map tracks:
- `value`: The stored value
- `add_clock`: HLC timestamp of the most recent add
- `removed`: Whether the entry is currently removed
- `remove_clock`: HLC timestamp of the most recent remove (if any)

**insert(key, value, clock)**: Add or update an entry, setting `add_clock = clock`.

**remove(key, clock)**: Mark the entry as removed only if `clock > add_clock`.

**merge(other)**: For each key present in either map:
1. Take the maximum `add_clock` across both sides
2. Take the maximum `remove_clock` across both sides
3. Merge values recursively if both sides have the key
4. Apply **add-wins** semantics: the entry is removed only if `remove_clock > add_clock`

### Add-Wins Semantics

When an add and a remove are concurrent (neither causally dominates the other), the add wins. This is because:
- Concurrent operations have incomparable HLCs (one is not strictly greater)
- The `replica_id` tiebreaker in HLC ordering means a concurrent add at a higher replica ID will have `add_clock > remove_clock`
- More precisely: the entry is considered removed only when `remove_clock > add_clock` in the merged state

### Correctness

- **Commutativity**: Merge takes the max of each clock component and applies the same add-wins rule—order doesn't matter.
- **Idempotence**: Merging a map with itself produces the same clocks and thus the same removed status.
- **Associativity**: Max operations are associative, and value merges (via CrdtMerge) are associative by contract.

## Scene Graph

### Design

The scene graph composes the above primitives:

```
Scene = ORMap<EntityId, Entity>

Entity {
    transform: Transform { x, y, rotation, scale_x, scale_y }  // each LWWRegister<f64>
    physics: Physics { mass, restitution, velocity_x, velocity_y, is_static }
    visual: Visual { shape, color, width, height, radius }
    meta: Meta { name }
}
```

### Conflict Resolution

- **Entity-level**: ORMap handles add/remove conflicts with add-wins
- **Field-level**: Each field is an independent LWWRegister, so concurrent edits to different fields never conflict
- **Same-field**: LWWRegister selects the write with the highest HLC timestamp

This means two users can simultaneously:
- Move different entities (no conflict)
- Edit different fields of the same entity (no conflict)
- Edit the same field of the same entity (HLC determines winner)

### Correctness

Since Entity implements CrdtMerge by delegating to each component's merge, and each component delegates to its LWWRegisters, the entire scene graph inherits the commutativity, associativity, and idempotence properties from the leaf-level CRDTs.
