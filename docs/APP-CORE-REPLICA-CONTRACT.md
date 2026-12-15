# APP–CoRE Replica Lifecycle Contract

## Status

Design contract for the next implementation step. This document does not claim that APP
currently owns physical replicas or that CoRE events are applied to a live allocator.

## Current boundary

The current implementation has three distinct responsibilities:

- CoRE's `RuntimeEventProcessor` is authoritative for confirmed physical replica
  publication, transfer commit, pinning, and eviction.
- `CoreResidencySnapshot` captures exact confirmed locations for an explicit set of
  logical blocks, together with the authoritative arena generation and event sequence.
- `CoreResidencyReconciler` maintains a read-only APP-side projection. It preserves
  multiple physical replicas per logical block, applies only covered blocks, and rejects
  stale or conflicting snapshots.

The APP policy in `sgf-recall` ranks logical cache blocks. `TieredCache` in
`sgf-bench` is a synthetic simulator keyed by `u64` block IDs. Neither is a physical
allocator interface. In particular, a `u64` simulator identity must not be used as a
lossy substitute for `LogicalBlockId`, and a set of physical replicas must not be
collapsed into one location.

## Required identity model

The integration boundary must preserve both levels of identity:

1. **Logical identity:** the complete `LogicalBlockId`, including namespace and prefix
   digest. This is the unit APP policy reasons about.
2. **Physical identity:** one exact `ReplicaLocation` (including allocation/object ID,
   instance where applicable, and arena generation). A logical block may have zero, one,
   or many physical replicas.

The directory shape is therefore logically equivalent to:

```text
LogicalBlockId -> Set<ReplicaLocation>
```

A physical replica is uniquely addressed by the pair
`(LogicalBlockId, ReplicaLocation)`. Replica addition/removal must operate on that pair,
not on the logical block alone.

## Lifecycle operation contract

A future mutable APP-facing replica directory should accept explicit lifecycle operations
with the following metadata:

- arena generation;
- CoRE event sequence;
- logical block identity;
- exact physical replica location;
- operation kind: publish or retire.

The implementation must enforce these rules before mutating state:

1. Reject a generation older than the active generation.
2. On a newer generation, invalidate all prior-generation physical replicas before
   accepting operations from the new generation.
3. Reject an event sequence older than the last accepted sequence in the same generation.
4. Treat an exact replay of the same operation at the same sequence as idempotent.
5. Reject a different operation claiming an already accepted sequence.
6. Reject a location whose embedded generation differs from the operation generation.
7. Publish adds only the specified physical replica; it must not overwrite sibling replicas.
8. Retire removes only the specified physical replica. The logical block remains present
   while any other replica exists.
9. A rejected operation leaves the directory and its fencing cursor unchanged.

Sequence handling is stream-scoped: if multiple producers are introduced later, they must
first be serialized into one authoritative CoRE order or carry independent producer
identities and cursors. A single global cursor must not silently merge unrelated streams.

## Relationship to snapshot reconciliation

The existing snapshot reconciler remains the bootstrap and repair mechanism because it
can establish complete state for an explicitly covered block set. Incremental lifecycle
operations may be added only after their stream identity, replay semantics, and atomicity
are specified. Snapshot and event paths must share one fencing model; neither may roll
back state accepted by the other.

A snapshot may remove a replica only when its block is in `observed_blocks`. An
incremental retire operation may remove only the exact physical replica named by the
authoritative event. Absence outside snapshot coverage is unknown, not evidence of
eviction.

## APP policy and allocator separation

APP may select a logical block as an eviction candidate, but it does not thereby own or
perform physical eviction. The runtime/allocator remains responsible for:

- checking pins and other physical constraints;
- choosing which exact replica to reclaim;
- committing the physical operation;
- emitting the authoritative CoRE lifecycle event.

Removing one redundant replica must not call APP's logical-unresident bookkeeping while
another replica remains. APP may forget a logical block only after the authoritative
directory confirms that its final physical replica is gone.

No API in this contract performs tensor movement, memory allocation, DMA, transfer, or
live synchronization with an external runtime.

## Implementation gates

Before connecting this contract to `TieredCache` or an allocator:

- introduce an APP-facing multi-replica representation keyed by exact logical and
  physical identities;
- implement generation- and sequence-fenced publish/retire operations with atomic
  rejection and idempotent replay;
- test two replicas for one block, retiring one while retaining the other, duplicate
  publication/retirement, conflicting sequence, stale sequence, stale generation,
  generation rollover, and failed-operation non-mutation;
- define how logical APP eviction candidates map to physical replica selection without
  weakening CoRE pin/transfer fencing;
- keep the existing `u64` simulator API explicitly synthetic until a lossless identity
  adapter is designed.

Only after these gates pass should a separate change connect APP decisions to a runtime
adapter. That integration must still distinguish a policy decision from a committed
physical operation.
