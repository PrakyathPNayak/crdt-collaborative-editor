# CRDT Semantics

This document provides a detailed explanation of the CRDT properties, merge
semantics, and conflict resolution rules used in the collaborative editor.

## Fundamental Properties

All CRDT types in this project satisfy three properties that guarantee
**Strong Eventual Consistency (SEC)**:

### 1. Commutativity
```
merge(A, B) = merge(B, A)
```
The order in which two states are merged does not affect the result.

### 2. Associativity
```
merge(merge(A, B), C) = merge(A, merge(B, C))
```
The grouping of merge operations does not affect the result.

### 3. Idempotence
```
merge(A, A) = A
```
Merging a state with itself produces no change.

## Hybrid Logical Clock (HLC)

The HLC provides globally unique, causally ordered timestamps:

```
HLC = (wall_time, counter, replica_id)
```

### Total Order

HLCs are compared lexicographically: `wall_time` first, then `counter`, then
`replica_id`. This guarantees a total order — no two distinct HLCs are equal.

### Causal Consistency

If event A happens-before event B on the same replica, then `HLC(A) < HLC(B)`
because either `wall_time` advances or `counter` increments.

### Tiebreaking

When two replicas generate events at the same wall time and counter, the
`replica_id` serves as a deterministic tiebreaker.

## LWWRegister

The Last-Writer-Wins Register stores a `(value, timestamp)` pair.

### Merge Rule
```
merge(A, B) = if A.timestamp > B.timestamp then A else B
```

### Conflict Resolution
The write with the highest HLC timestamp wins. In case of wall time ties,
the counter and replica_id break the tie deterministically.

## ORMap (Observed-Remove Map)

The Observed-Remove Map tracks entries with independent add and remove clocks.

### Entry State
Each entry maintains:
- `value`: The stored CRDT value
- `add_clock`: HLC of the most recent add
- `remove_clock`: HLC of the most recent remove (if any)
- `removed`: Whether the entry is currently invisible

### Merge Algorithm

For each key present in either map:

1. Compute `max_add = max(self.add_clock, other.add_clock)`
2. Compute `max_remove = max(self.remove_clock, other.remove_clock)`
3. Determine visibility: `removed = max_remove > max_add`
4. **Only if visible**: merge the values recursively via `CrdtMerge`
5. Update clocks

### Add-Wins Semantics

When an add and remove are concurrent (neither causally dominates), the add
wins. This is because concurrent operations have the same wall time, and the
tiebreaker (counter + replica_id) determines whether `add_clock > remove_clock`
or vice versa. The "add-wins" policy means entries re-appear rather than
disappear when there's ambiguity.

### Critical: Value Merge Guard

Values are **only merged if the entry will be visible** after the merge. This
prevents removed entry values from contaminating live entries — a violation of
Strong Eventual Consistency that was fixed in this implementation.

## Scene Graph

The scene composes these primitives:

```
Scene = ORMap<EntityId, Entity>
Entity = { Transform, Physics, Visual, Meta }
Each field = LWWRegister<T>
```

### Conflict Resolution Levels

1. **Entity-level**: ORMap handles add/remove with add-wins
2. **Field-level**: Independent LWWRegisters — no conflict between different fields
3. **Same-field**: HLC timestamp determines the winner

This means concurrent edits to different fields of the same entity both survive.
