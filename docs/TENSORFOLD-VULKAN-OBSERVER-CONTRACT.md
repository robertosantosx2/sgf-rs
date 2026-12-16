# TensorFold Vulkan paged-KV observer contract

**Status:** SGF-RS-side interface proposal; not an upstream API and not yet reviewed by TensorFold maintainers.  
**Target:** ashhart/TensorFold, engines/vulkan_tf.  
**Boundary:** Stage A (TensorFold-owned read-only observer) and Stage B (SGF-RS read-only projection).  
**Authority:** TensorFold remains the sole owner of pool allocation, page mappings, references, Vulkan synchronization and reclamation.

This document makes the observer proposal precise enough to implement and test independently. It does not authorize changes in TensorFold, claim that its maintainers have accepted the interface, or make the current public C ABI sufficient for a live adapter.

## 1. Non-negotiable properties

1. **Read-only:** observer registration, draining and snapshot reads cannot allocate, free, remap, pin, unpin, evict or otherwise mutate pool state.
2. **Engine-authoritative:** records describe transitions that have already committed inside the pool owner. SGF never infers a successful transition from a request or attempted operation.
3. **Lifetime-safe identity:** a physical slot is identified by pool generation, slot index and slot-lifetime generation. A bare slot index is never an identity.
4. **Logical/physical separation:** virtual token-page identity and physical backing-slot identity are separate fields. Neither is derived from the other.
5. **GPU-safe reuse:** host reference count reaching zero is not sufficient to report a slot reusable. Reuse is reported only after the engine's sparse-binding, DMA and timeline rules establish safety.
6. **Bounded and loss-detecting:** observation has a fixed memory bound. Any lost record is detectable; the consumer can repair from a complete authoritative snapshot.
7. **No opaque handles:** no Vulkan handle, device address, pointer, allocator object, or process-local address is exported.
8. **Optional with no behavior change:** with no observer registered, the pool follows the existing execution path and behavior.
9. **No lock inversion/re-entrancy:** the observer is never called back into SGF and no user callback runs while allocator/pool locks are held.
10. **No VRAM overclaim:** internal slot reuse is reported as pool capacity reuse, never as memory returned to the Vulkan driver.

## 2. Identity model

All identifiers are fixed-width integers or opaque values owned by TensorFold. Their exact Zig/C representation is an upstream implementation choice; the semantic fields are normative for the bridge.

| Identity | Required fields | Lifetime |
|---|---|---|
| Runtime instance | opaque runtime instance ID | one loaded engine instance |
| Pool identity | runtime instance + pool ID + pool generation | one pool construction |
| Physical slot lifetime | pool identity + physical slot index + slot generation | one acquisition/allocation lifetime of that slot |
| Logical token page | pool identity + virtual-buffer ID + virtual page index | one logical mapping identity |
| Event position | pool identity + monotonically increasing sequence | one committed pool lifecycle transition |

A slot generation increments **before** a reused slot is published as acquired. It must not wrap silently. If the counter would overflow, the pool must fail closed for observer identity or retire/recreate the pool with a new pool generation; it must not alias an earlier lifetime.

A logical page should include enough stable engine-owned coordinates to distinguish virtual buffers/stripes and page positions. The bridge must not assume a universal page size or infer token ranges from a physical slot. If token geometry is available, report it as descriptive metadata alongside the stable logical identity.

A pool generation changes on every pool creation, including destruction/recreation at the same address or with the same local numeric ID. Pointer reuse is irrelevant and must never be visible in the public identity.

## 3. Event envelope and ordering

Every record carries protocol major/minor version, runtime instance ID, pool ID and pool generation, a monotonically increasing per-pool sequence number, event kind and typed payload, plus source-side flags indicating normal event, overflow/gap indication, or terminal pool-generation invalidation.

The sequence advances only for committed state transitions that the observer contract promises to expose. It is not a GPU timeline value. Vulkan timeline values remain private implementation details unless the maintainer explicitly decides they are safe, stable, and necessary to expose; SGF only needs the engine's semantic GPU-safe decision.

Events from different pools are not globally ordered. Consumers order by runtime instance, pool ID, pool generation and sequence, not by wall-clock timestamps or arrival order across pools.

### Required event kinds

| Event | Required payload | Meaning |
|---|---|---|
| PoolCreated | pool identity, pool configuration summary | New pool generation is active |
| SlotAcquired | slot-lifetime identity | Slot lifetime is allocated and published |
| PageMapped | logical page, slot lifetime | Logical page now maps to this physical slot |
| PageUnmapped | logical page, prior slot lifetime | That mapping has been removed |
| CopyOnWrite | logical page, old slot lifetime, new slot lifetime | A committed COW mapping transition |
| ReferenceChanged | slot lifetime, old/new reference count, reason | Diagnostic explanation of reference ownership |
| SnapshotRetained | snapshot ID, referenced slot lifetimes | Snapshot acquired references |
| SnapshotRestored | snapshot ID, resulting logical mappings | Restore operation committed |
| SnapshotReleased | snapshot ID, released slot lifetimes | Snapshot references released |
| SlotReusable | slot lifetime, reuse-safety class | Engine confirms this exact slot lifetime may be reused |
| PoolDestroyed | pool identity, final sequence | Pool generation is invalidated |

Reference-count events are diagnostic, not permission for SGF to reclaim. A consumer must tolerate the engine coalescing diagnostic count updates if the sequence and snapshot contract remains complete. Mapping, identity, snapshot and safe-to-reuse transitions may not be silently coalesced.

### Reuse-safety class

SlotReusable must distinguish at least:

- **PoolCapacityReusable:** the physical slot may be acquired for another allocation within the same pool; backing slab memory remains owned by the pool.
- **BackingReleased:** only if the engine actually releases backing storage from the pool to the Vulkan allocator/driver and can prove that fact.

The first observer version need only promise PoolCapacityReusable. It must not emit BackingReleased unless a separately reviewed implementation proves the stronger effect.

## 4. Snapshot and overflow recovery

A bounded event stream cannot promise lossless delivery under arbitrary consumer stalls. It must promise detectable loss and a repair path.

### 4.1 Stream contract

- The producer uses bounded, preallocated storage or an equivalently bounded mechanism.
- A successful enqueue preserves the event's assigned sequence.
- If the queue cannot accept a record, the producer latches an overflow condition for that pool. It must not silently continue as though the stream were complete.
- The consumer can observe overflow or a sequence gap and must mark its projection **incomplete** immediately.
- Once incomplete, the consumer must not use that projection for any future control decision. Stage B is read-only regardless, but this rule prevents stale state being mistaken for authoritative residency.
- The consumer requests a full snapshot through a safe pool-owned API. It then resumes event application strictly after the snapshot watermark.

The producer must not block allocator progress waiting for SGF. Overflow is a telemetry fault, not a pool allocation failure.

### 4.2 Authoritative snapshot

A snapshot contains:

- exact pool identity and generation;
- a consistent through-sequence watermark;
- all currently active logical-page mappings;
- each mapped physical slot's current lifetime generation;
- current snapshot identities and their retained slot lifetimes, or an equivalent complete reference-owner representation;
- current slot state sufficient to distinguish acquired, mapped, pending-safe, and reusable;
- persistent per-physical-slot-index generation high-watermarks, including indices with no currently allocated slot; these survive slot release/recycling until the pool generation is destroyed;
- whether any GPU submission/synchronization state is uncertain;
- a completeness marker and snapshot schema version.

The snapshot must be internally consistent at one pool-owned observation point. It may be copied under the pool's synchronization regime, but it must not expose mutable internal containers or keep allocator locks held while the consumer processes it.

After accepting a snapshot through sequence N, the consumer applies only events with sequence greater than N. Duplicate events at or below N are ignored. A gap after N invalidates the projection and requires another snapshot.

If a complete snapshot cannot be produced because submission state is uncertain or the pool is being destroyed, the API returns a typed unavailable/incomplete result. It must not return a partial snapshot labelled complete.

### 4.3 Destruction

PoolDestroyed invalidates every identity under that pool generation. Late events for the destroyed generation are rejected. A newly created pool, even with reused local IDs, has a different pool generation and starts a new sequence domain.

## 5. Stage B: SGF projection rules

Stage B maps observer facts into existing SGF concepts without acquiring control authority.

| TensorFold observer field | SGF projection |
|---|---|
| runtime instance + pool generation | CoRE runtime namespace, with an explicit CoRE arena-generation binding |
| logical page + active/snapshot view | LogicalBlockId supplied by an exact SGF content-identity resolver; never inferred from virtual coordinates |
| runtime instance + pool ID/generation + slot index/generation + CoRE arena generation | lossless ReplicaLocation::TensorFoldVulkan variant |
| per-pool sequence | CoRE source sequence/fence for this adapter stream |
| map/unmap/COW | replica publication/retirement projection, preserving old and new copies |
| snapshot retain/release | reference/pin visibility; never an APP eviction instruction |
| SlotReusable(PoolCapacityReusable) | native slot is available for reuse inside TensorFold; not a claim that the logical KV block was evicted or VRAM freed |
| overflow or incomplete snapshot | invalidate projection and require authoritative resynchronization |
| pool destruction | invalidate all pool-generation-scoped locations |

SGF-RS now adds a dedicated ReplicaLocation::TensorFoldVulkan variant. It preserves runtime instance, CoRE arena generation, pool ID, pool generation, physical slot index and slot-lifetime generation as separate fields. The bridge does not hash, truncate, or overload the existing InstanceHbm/Host allocation fields. The CoRE arena generation is supplied explicitly by the adapter binding; it is not inferred from TensorFold's runtime-instance ID.

The bridge must preserve multiple physical replicas for one logical block. Snapshot sharing is not equivalent to independent duplicate physical copies: the observer's owner/reference facts must remain distinguishable from the directory's replica count.

No SlotReusable event by itself removes a logical block from CoRE. It describes allocator capacity, not necessarily logical residency. Logical mapping retirement is driven by committed PageUnmapped/pool lifecycle facts and reconciled against all remaining mappings/snapshots.

## 6. Threading and performance constraints

The upstream implementation may choose a ring buffer, a pull cursor, or a poll/drain interface. The contract requires:

- bounded memory and no unbounded per-event heap allocation on the pool hot path;
- no callback into external code under pool/allocator locks;
- no blocking wait on SGF or an external process;
- no change to Vulkan submission ordering or queue ownership;
- no new synchronization dependency on an observer consumer;
- explicit observer registration/unregistration lifetime;
- safe behavior if the observer disappears, stalls, or overflows;
- metrics for dropped records and maximum queue occupancy, without making aggregate metrics a substitute for event identity.

An observer implementation should be opt-in and should not require the C ABI to expose internal Zig types. A narrow versioned C-compatible interface can be considered by TensorFold maintainers, but the semantic contract should not dictate its exact ABI prematurely.

## 7. Conformance test matrix

The following tests are required for Stage A and the SGF-side projection. Host-side tests establish event semantics; only TensorFold's Vulkan-device tests can establish real sparse-binding/DMA/timeline safety.

| Test | Stimulus | Required result |
|---|---|---|
| Pool generation | destroy and recreate pool with same local ID | new pool generation; old identities rejected |
| Slot ABA | acquire, release, reacquire same physical slot | slot generation increments; old identity never resolves |
| Logical/physical distinction | map two virtual pages to different slots; COW one | logical IDs remain stable; new physical lifetime is distinct |
| Mapping order | map, unmap, remap | event sequence describes each committed transition in order |
| Snapshot sharing | retain parent snapshot, branch, release one owner | shared slot remains live until final engine reference is gone |
| COW | write shared page | COW event names old and new lifetimes and committed mapping |
| Refcount diagnostics | retain/release multiple references | counts do not underflow; diagnostic events correlate to exact slot lifetime |
| GPU pending work | refs reach zero while submission/timeline is pending or uncertain | no SlotReusable event |
| GPU safe completion | complete required sparse/DMA/timeline work | exactly one safe reuse transition for that slot lifetime |
| Queue overflow | stall consumer until bounded queue fills | overflow/gap detectable; projection marked incomplete |
| Snapshot repair | take consistent snapshot after overflow | snapshot watermark and mappings restore a complete projection |
| Duplicate delivery | replay an event twice | second delivery is idempotently ignored |
| Out-of-order/gap | skip or reorder a sequence | projection rejected and snapshot requested |
| Destroy with outstanding refs | destroy pool with snapshots/requests outstanding | pool invalidation follows engine's existing safe destruction rules |
| No VRAM claim | recycle a slot while slab remains allocated | report pool capacity reuse only |
| Observer disabled | run same host fixture with observer off/on | pool-visible behavior and allocation decisions unchanged |

## 8. Stage gates

- **A0 — maintainer review:** agree on ownership point, event semantics, overflow recovery and whether this belongs under #2444 or a separately tracked follow-up. No TensorFold code before this gate.
- **A1 — engine observer:** implement typed events, bounded delivery, authoritative snapshot and the Stage A conformance tests inside TensorFold.
- **B1 — SGF projection:** implement a read-only adapter against the accepted observer schema; add replay, overflow-repair, ABA and multi-replica tests in SGF-RS.
- **B2 — integration fixture:** consume a captured observer stream and snapshot from TensorFold host tests; compare the projected state with the engine's authoritative snapshot.
- **C — control:** explicitly out of scope here; requires a separate maintainer-approved design and atomic engine-side revalidation/reclaim.
- **D — hardware:** Vulkan-device validation against supported hardware/driver/model configurations. No Android/Mali support is implied.

## 9. Current evidence boundary

The SGF-RS source audit identifies the Vulkan pool, snapshot, COW, DMA lifetime and public C ABI surfaces. It establishes why a live adapter cannot safely be built against the current public C ABI alone. This document is a proposed contract derived from that source-level analysis, not a claim that TensorFold already exposes these events.

The first implementation should be reviewed against the current upstream main commit at the time work is authorized. The previously audited source pin is not a permanent integration pin. No upstream implementation, MSI validation, Vulkan-device test, Android test, GPU benchmark or runtime KV restoration test is implied by this document.

## 10. Related design

- TensorFold Vulkan source audit: docs/TENSORFOLD-VULKAN-ADAPTER-AUDIT.md
- Engine-neutral integration architecture: docs/ENGINE-INTEGRATION-ARCHITECTURE.md
- CoRE engine-adapter boundary: docs/CORE-ENGINE-ADAPTER-CONTRACT.md
- SGF-RS: https://github.com/robertosantosx2/sgf-rs
- TensorFold #2444: https://github.com/ashhart/TensorFold/issues/2444


## 11. Upstream freshness check (2026-12-15)

After drafting this contract, upstream main advanced to `b1beef3946a03f14751eefc2614789fbd388b3b8`. The ten-commit delta from `88b4e863bb57ba0504ba7abfd74a3e256cc78ed1` changes `engines/vulkan_tf/src/paged_kv.zig` but does not add an observer or a public lifecycle API.

The reviewed paged-KV delta adds checked arithmetic for sparse-bind counts, guards page-slot release against out-of-range/zero-ref inputs, checks slab growth against u32 exhaustion, makes snapshot deinitialization idempotent, and makes snapshot/restore reference increments checked with rollback on partial failure. It also adds host regression tests for sparse-bind count overflow, double snapshot deinit, release underflow/OOB, invalid snapshots and reference-count overflow.

The changes strengthen the existing allocator's error handling; they do not add pool generations, slot-lifetime generations, exported logical-to-physical mappings, lifecycle sequencing, overflow recovery, or a read-only observer. The public C header, DMA lifetime tracker and server-slot source were unchanged in this ten-commit comparison. The observer/API gap therefore remains.

This is a source-level freshness check, not a complete re-audit of every TensorFold subsystem. Before any upstream implementation, refresh main again and inspect every touched lifecycle file. The current checked pin is not a permanent integration pin.

- [Current upstream main](https://github.com/ashhart/TensorFold/commit/b1beef3946a03f14751eefc2614789fbd388b3b8)
- [Paged-KV source at the checked pin](https://github.com/ashhart/TensorFold/blob/b1beef3946a03f14751eefc2614789fbd388b3b8/engines/vulkan_tf/src/paged_kv.zig)
- [DMA lifetime source at the checked pin](https://github.com/ashhart/TensorFold/blob/b1beef3946a03f14751eefc2614789fbd388b3b8/engines/vulkan_tf/src/gpu_dma_lifetime.zig)
- [Public Vulkan C ABI at the checked pin](https://github.com/ashhart/TensorFold/blob/b1beef3946a03f14751eefc2614789fbd388b3b8/engines/vulkan_tf/include/vulkan_tf.h)

## 12. SGF-side projection prototype

The draft branch now contains `crates/sgf-cache/src/tensorfold_projection.rs`, a host-only projection model that deliberately does not depend on a TensorFold API or mutate engine state.

It uses lossless composite identities for pool generations, physical slot lifetimes and logical virtual pages. It fences slot-index reuse with a strictly increasing lifetime generation, applies only contiguous per-pool events, treats duplicate sequence delivery as idempotent, and marks the projection incomplete on a sequence gap. Recovery requires a complete authoritative snapshot with a through-sequence watermark; uncertain or incomplete snapshots are rejected. Snapshot repair also rejects a watermark-newer snapshot that rolls back any slot-lifetime generation already observed for a slot index in the same pool generation.

The prototype also models mapping/unmapping, COW, snapshot-held slot lifetimes, multiple logical mappings to one physical lifetime, and the distinction between pool-capacity reuse and backing release. Stage B now includes a read-only `project_core_replicas` function and a `PageVersion` resolver key that distinguishes the active page-table version from each retained snapshot version. This is necessary because COW can make the active contents diverge from the same virtual page retained by an older snapshot. The caller must supply the exact `LogicalBlockId` for each version; the bridge does not invent content identity from a virtual address.

The resulting projection preserves multiple physical replicas of one logical block and rejects a physical slot claimed by conflicting logical identities. Multiple logical page aliases or snapshot versions that resolve to the same content identity and physical slot lifetime canonicalize to one replica pair; aliases that resolve to different content identities for that same physical lifetime are rejected. The tests cover both cases. It returns a detached set of `(LogicalBlockId, ReplicaLocation::TensorFoldVulkan)` pairs; it does not mutate the CoRE directory, issue APP eviction requests, or control TensorFold. The new location variant preserves every composite identity field and carries the explicitly bound CoRE arena generation for existing event fencing.

GitHub Actions host validation is the only evidence for this prototype. It does not validate a live adapter, TensorFold observer behavior, Vulkan synchronization safety, MSI hardware, Android/Mali, model behavior or performance, and it must not be interpreted as upstream API acceptance.


### 12.1 Snapshot generation watermarks

The projection snapshot schema now carries `slot_generation_watermarks`: one nonzero, unique high-watermark per physical slot index, including indices that are currently absent from the active, mapped, retained, and reusable slot sets. This is required because a slot index can leave every live-state collection after release while its prior lifetime generation must still remain fenced against stale snapshot repair. A complete snapshot must preserve these counters for the entire pool generation; resetting them is not permitted. Every represented live/reusable lifetime must agree exactly with its index watermark. The SGF projection rejects duplicate/zero watermarks, rejects a snapshot that omits any previously observed index watermark, and rejects a later-watermarked snapshot that lowers a previously observed counter even when that index is absent from the snapshot's live slot collections. This remains a host-side consumer contract: TensorFold must implement and test the authoritative persistence of these watermarks before Stage B can be connected to a live observer.
