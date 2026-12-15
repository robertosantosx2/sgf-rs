# CoRE engine-adapter boundary for correlated replica eviction

**Status:** engine-neutral adapter contract; no production adapter or allocator implementation is included.
**Scope:** the boundary between APP eviction intent, CoRE's authoritative event stream, and an engine-owned physical replica reclaimer.

## 1. Purpose

PR #108 established correlated proposal and confirmation events in the in-process replay processor. This document defines the next boundary without pretending that the replay processor is a live transport or allocator.

The adapter is an orchestration boundary. It must preserve three distinct facts:

1. APP selected one exact logical block and physical replica for possible reclamation.
2. CoRE admitted or rejected that request against its authoritative generation, sequence, directory and pin state.
3. The engine physically reclaimed that exact replica, after an atomic final check, and CoRE recorded the authoritative confirmation.

Accepted is not permission to skip the engine's final safety check. Committed is never inferred from an APP decision, a successful request submission, a timeout, or a best-effort allocator call.

## 2. Ownership

| Component | Owns | Must not do |
|---|---|---|
| APP policy | Victim ranking and exact target selection | Free engine memory or clear CoRE residency |
| APP residency projection | Read-only view updated by accepted snapshots/events | Invent a physical move or infer reclamation |
| CoRE event authority | Generation/sequence fencing, proposal correlation, pin and directory checks, event ordering | Claim that a physical action succeeded without engine confirmation |
| Engine adapter | Mapping common identities to native handles; event transport; orchestration | Weaken identity, fencing, pin, or allocator constraints |
| Native allocator/runtime | Buffer/page ownership, active-use tracking, synchronization, final eligibility check and physical reclamation | Reclaim a target based only on APP's ranking or CoRE's initial acceptance |

The adapter may translate an opaque native handle to/from ReplicaLocation, but the mapping must be lossless for the lifetime of the arena generation. A handle from an earlier generation must never resolve to a replacement allocation.

## 3. Required adapter operations

A concrete adapter must expose equivalent operations (the names are conceptual; implementations may use engine-native naming):

### 3.1 Submit an exact proposal

Input:
- non-zero proposal_id, unique within the runtime generation;
- LogicalBlockId and exact ReplicaLocation;
- observed arena generation and CoRE sequence.

The adapter submits EvictionProposalRequested on the authoritative ordered CoRE stream. It must return the response correlated to that exact ID. Duplicate IDs, stale observations, missing targets and pinned targets are not eligible for physical execution.

### 3.2 Revalidate and reclaim atomically

Only an Accepted response may proceed to the native engine. Immediately before reclamation, the adapter/allocator must atomically revalidate at least:
- the process/arena generation and exact native allocation identity;
- that the target still maps to the requested logical block and physical location;
- that no active request, pin, in-flight transfer, DMA/copy, or other engine-owned reference prevents reclamation;
- that the engine's own last-copy/required-replica constraints permit this operation;
- that no replacement allocation has reused the native slot.

The eligibility check and transition into reclamation must be one engine-owned atomic operation or equivalent lock/lease protocol. A check followed by an unprotected free is insufficient.

If revalidation fails, do not emit a commit event. Return a typed rejection/failure and leave CoRE residency unchanged. If reclamation fails or is cancelled, preserve the engine's native rollback/ownership guarantees and do not claim success.

### 3.3 Confirm only after physical success

After the native allocator confirms that the exact target is physically reclaimed, submit EvictionCommitConfirmed with the original proposal ID, observed sequence, logical block and physical location, on the same authoritative ordered stream.

CoRE must validate the accepted proposal and exact target before retiring its directory entry. The adapter must surface the processor's correlated result; it must not synthesize Committed locally.

Only after the authoritative commit event is accepted may the APP consumer convert the result into a Retire lifecycle operation and ingest it through CoreReplicaResidencyState::apply_event. Constructing a response object alone does not update APP residency.

## 4. State machine

```text
APP proposal
   |
   v
CoRE proposal event
   |-- RejectedPinned / RejectedStale --> terminal rejection; no allocator call
   |
   '-- Accepted
          |
          v
Engine atomic revalidation + physical reclaim
          |-- ineligible / failed / cancelled --> no commit event; no APP retire
          |
          '-- physically reclaimed
                    |
                    v
          CoRE EvictionCommitConfirmed
                    |-- rejected --> report reconciliation fault; do not claim APP commit
                    |
                    '-- Committed
                              |
                              v
                    APP applies exact Retire event
```

A transport timeout is an unknown outcome, not a rejection and not a commit. The adapter must query/reconcile by proposal_id against the authoritative stream before retrying physical work. It must never blindly repeat a non-idempotent free after an ambiguous response.

## 5. Ordering, retry and failure rules

- Proposal IDs are unique per runtime generation. Reuse after restart is allowed only if the generation changes and the stream makes that boundary explicit.
- Proposal and commit events use the same authoritative stream and strictly increasing event sequence.
- The proposal's observed sequence is the cursor used to select the target; the request event itself advances the stream.
- A later event may make the proposal stale. The engine still performs its atomic native check; CoRE also revalidates at commit.
- A pin acquired after admission blocks reclamation. The adapter must not treat earlier Accepted as a pin lease.
- A failed physical operation emits no commit confirmation. Retry is permitted only after the adapter establishes that the prior attempt did not reclaim the target and that the proposal remains valid or a new proposal is admitted.
- If physical reclamation succeeds but commit-event delivery is ambiguous, reconcile the event stream by proposal ID. Do not free again. If the event cannot be reconciled, raise an operational consistency fault and retain enough native evidence for recovery.
- Retiring one physical replica must preserve sibling replicas for the same logical block.
- Runtime shutdown must account for accepted proposals and in-flight physical reclamations; unresolved work cannot be silently discarded.

## 6. Error model expected from a concrete adapter

The public adapter API should distinguish at least:
- stale generation/sequence or unknown target;
- pinned/active/in-flight target;
- native allocator refusal or capacity/constraint failure;
- physical operation failure or cancellation;
- event transport failure before submission;
- ambiguous event transport outcome after submission;
- CoRE commit rejection after physical success (a consistency fault requiring reconciliation).

Do not collapse these into a boolean or a single generic error. Preserve the proposal ID and exact target in diagnostics. Error types should use Result, document recovery semantics, and avoid exposing engine-private pointer values in logs.

## 7. Required conformance tests

A concrete engine adapter is not conformant until tests cover:
1. rejected stale and pinned proposals never call the physical reclaimer;
2. accepted proposal still fails safely if a pin appears before the atomic native check;
3. a target replaced/reused at the same native slot is not reclaimed under the old generation;
4. active use, transfer, DMA and allocator constraints block reclamation;
5. successful physical reclaim emits one exact correlated commit event;
6. commit target/ID/generation mismatch does not mutate CoRE or APP projection;
7. one of multiple physical replicas can be retired while siblings remain;
8. physical failure/cancellation emits no commit event and leaves source ownership coherent;
9. duplicate delivery and retry do not double-free;
10. ambiguous commit delivery is reconciled by proposal ID without repeating physical reclamation;
11. shutdown refuses or drains unresolved accepted proposals;
12. APP projection changes only after the authoritative retire event is ingested.

The tests must exercise the native allocator's real synchronization/ownership primitive, not just a mock that returns success. Mocks remain useful for deterministic orchestration tests but are not evidence of physical safety.

## 8. Deliberate non-goals

This contract does not define a network protocol, process transport, async executor, allocator ABI, lock strategy, device synchronization primitive, or engine-specific native handle. Those choices depend on the first target runtime and must be designed against its actual source and maintainer-supported hooks.

It does not connect TieredCache to CoRE, collapse multiple physical replicas into one location, or make CoreReplicaResidencyState an allocator. The existing RuntimeEventProcessor remains a single-threaded in-process replay contract.

## 9. Implementation gate

Before implementing a concrete adapter:
- select one target engine and pin its source revision;
- inspect the exact allocation, pin/reference, synchronization, eviction and event-loop APIs;
- identify a maintainer-supported atomic revalidation/reclaim point;
- define lossless native-handle mapping and generation ownership;
- define ordered event submission and proposal-ID reconciliation;
- implement the conformance tests above against the engine's actual lifecycle;
- run the engine's own CI and target-runtime validation separately from SGF-RS CI.

Until these conditions are met, this repository claims only the typed replay contract and this adapter boundary—not live engine integration, physical eviction, GPU safety, or performance.


## 10. Selected engine: TensorFold Vulkan

The first concrete target is upstream [ashhart/TensorFold](https://github.com/ashhart/TensorFold), backend `engines/vulkan_tf`. The source-level audit, exact upstream revision, existing paged-KV ownership model, public API gap, and staged observer/control plan are documented in [TensorFold Vulkan adapter audit](TENSORFOLD-VULKAN-ADAPTER-AUDIT.md).

That audit is a design constraint for implementation: current public C ABI does not expose page lifecycle; page IDs are reused without a per-slot generation; page release returns capacity to TensorFold's slab pool rather than necessarily returning VRAM to the driver; and GPU queue/DMA lifetime must be respected. The first implementation must therefore be read-only lifecycle instrumentation owned by TensorFold, followed by an SGF projection. Physical eviction control is explicitly deferred until that seam and its Vulkan-device conformance tests exist.
