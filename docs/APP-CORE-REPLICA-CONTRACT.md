# APP–CoRE Replica Lifecycle Contract

## Status

Implemented metadata contract for APP-side CoRE residency projection. This document does not
claim that APP owns physical replicas or that CoRE events are applied to a live allocator.

## Current boundary

The current implementation has three distinct responsibilities:

- CoRE's `RuntimeEventProcessor` is authoritative for confirmed physical replica
  publication, transfer commit, pinning, and eviction.
- `CoreResidencySnapshot` captures exact confirmed locations for an explicit set of
  logical blocks, together with the authoritative arena generation and event sequence.
- `CoreReplicaResidencyState` is the unified APP-side projection and the consumer entry point
  for both snapshots and committed lifecycle events. It preserves multiple physical replicas
  per logical block and applies one generation/sequence fence across both input paths.
- `CoreResidencyReconciler` and `CoreReplicaLifecycleDirectory` remain lower-level standalone
  components; consumers combining both input paths should use `CoreReplicaResidencyState`
  rather than maintaining competing projections.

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

`CoreReplicaResidencyState` combines bootstrap/repair snapshots and incremental lifecycle
operations under one shared generation/sequence cursor. A snapshot establishes complete
state only for its explicitly covered block set; events affect only their exact
(logical block, physical location) pair. Exact replay of the most recently accepted input
is idempotent. A different input at the same sequence, or any older input in the active
generation, is rejected atomically. A newer generation invalidates all prior-generation
replicas before accepting the new observation.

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

## APP eviction proposal boundary

APP may submit a read-only proposal containing the observed arena generation, the exact
shared CoRE sequence, the complete logical block identity, and one exact physical
replica location. `CoreReplicaResidencyState::validate_eviction_proposal` accepts the
proposal only when all four values still match the current projection and the exact
logical/physical pair is resident.

A successful validation is only a point-in-time policy check. It does not reserve,
unpin, retire, or evict the replica, and it does not mutate the APP residency projection.
CoRE/allocator must independently revalidate pins and physical constraints when handling
the request, then publish the authoritative committed lifecycle event. Any intervening
CoRE event makes the proposal stale because its observed sequence no longer matches.

### Proposal response contract

Responses carry the caller-assigned proposal ID so APP can correlate asynchronous outcomes.
The response states have deliberately different meanings:

- `Accepted`: CoRE admitted the request for physical processing. This is not an eviction,
  does not release pins, and does not change APP residency.
- `RejectedPinned`: CoRE found the exact physical replica pinned and refused the request.
  The response reports the active generation and current committed sequence.
- `RejectedStale`: the proposal's observed generation or sequence no longer matches CoRE's
  authoritative cursor. The response reports the current cursor when available.
- `Committed`: the exact physical replica has been retired by an authoritative CoRE
  lifecycle event. The response is constructed from that committed `Retire` operation,
  and requires the same logical block, physical location and generation plus a later
  sequence than the proposal observation.

Only `Committed` may be treated as confirmation of physical reclamation. APP must still
ingest the corresponding lifecycle operation through `CoreReplicaResidencyState`; building
a response object does not mutate its projection.

The runtime event protocol is version 2 for this additive correlated lifecycle contract.
The versioned `RuntimeEvent` stream now carries `EvictionProposalRequested` and
`EvictionCommitConfirmed` events. Both include the caller's `proposal_id`, observed sequence,
and exact logical/physical target; the envelope carries the arena generation and ordered
CoRE sequence. `RuntimeEventProcessor` records the correlated admission response, retains
accepted proposals until resolution, and exposes the response by proposal ID. A commit event
is accepted only for a previously accepted proposal with the exact same target and
observation. The processor rechecks the pin and directory state when replaying the commit
confirmation, rejecting an inconsistent trace without advancing its cursor. A production
engine adapter must also revalidate pins and allocator constraints atomically immediately
before the physical action; it must not reclaim a replica merely because the proposal was
accepted. A commit-time pin rejection is correlated back to the same proposal ID, and the
accepted proposal remains retryable after the pin is released. APP can convert the processor
response into its lifecycle response type and ingest the resulting exact `Retire` operation
separately.

This is now an end-to-end typed event contract within the in-process replay harness; it is
not a network/process transport, a production engine adapter, or a live allocator
integration. A real engine adapter must serialize these events on the authoritative CoRE
stream and emit `EvictionCommitConfirmed` only after physical reclamation succeeds.

This deliberately leaves policy ranking and physical execution separate: APP identifies
the exact replica it prefers to reclaim; CoRE retains authority to accept or reject the
physical operation.

## Implementation gates

Before connecting this contract to `TieredCache` or an allocator:

- [x] introduce an APP-facing multi-replica representation keyed by exact logical and
  physical identities;
- [x] implement generation- and sequence-fenced publish/retire operations with atomic
  rejection and idempotent replay;
- [x] unify snapshot and event paths under one fence, including coverage-limited snapshot
  reconciliation and stale/cross-path conflict rejection;
- [x] test two replicas for one block, retiring one while retaining the other, duplicate
  publication/retirement, conflicting sequence, stale sequence, stale generation,
  generation rollover, and failed-operation non-mutation;
- [x] define a read-only proposal carrying exact logical/physical identity and the
  observed generation/sequence, rejecting stale or nonresident targets without mutation;
- [x] define correlated CoRE response states for admission, pin/stale rejection, and
  confirmation derived only from an exact committed physical retirement;
- [x] carry proposal IDs and exact targets through typed CoRE request/commit events, with
  processor-owned response correlation and commit-time pin/target revalidation;
- keep policy ranking separate from allocator execution; CoRE must revalidate pins and
  commit the physical operation before APP residency changes;
- keep the existing `u64` simulator API explicitly synthetic until a lossless identity
  adapter is designed.

Only after these gates pass should a separate change connect APP decisions to a runtime
adapter. That integration must still distinguish a policy decision from a committed
physical operation.
