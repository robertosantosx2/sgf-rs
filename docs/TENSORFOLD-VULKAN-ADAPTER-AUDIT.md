# TensorFold Vulkan adapter: source audit and integration plan

**Selected upstream:** [ashhart/TensorFold](https://github.com/ashhart/TensorFold)
**Audited upstream revision:** `0b01f68f79a7aad7ed65d1f6f4df717c4c5d0826` (`main`, 2026-12-15)
**Backend selected for the first adapter:** `engines/vulkan_tf`
**Upstream toolchain:** Zig `0.17.0`
**Upstream license:** Apache-2.0
**Status:** source-level audit and staged integration contract; no TensorFold source is modified and no live adapter is claimed.

## 1. Decision and scope

TensorFold upstream is the engine target. The first adapter investigation is limited to the native Vulkan engine and its paged KV implementation. It is not a generic adapter for every TensorFold model family or backend.

The audited upstream tree contains `engines/vulkan_tf` and `engines/mlx_tf`; it does not contain a `cuda_tf` engine directory at this revision. The Vulkan engine README describes its supported hardware as AMD RDNA GPUs on Windows and Linux. Therefore this audit does **not** establish support for Android, ARM64, or Mali GPUs. The Xiaomi Android reference device remains a separate compatibility/qualification target; it must not be used to infer Vulkan backend support from the existence of Vulkan on the device.

The upstream `v1.3.4` tag is not the integration base. Work must target the audited current `main` revision above and refresh that pin before any implementation begins.

## 2. Source surfaces inspected

The source audit covered these upstream files at the pinned revision:

- `engines/vulkan_tf/src/paged_kv.zig`
- `engines/vulkan_tf/src/inkling2_model_01.zig`
- `engines/vulkan_tf/src/inkling2_05.zig`
- `engines/vulkan_tf/src/server_inkling.zig`
- `engines/vulkan_tf/src/server_slots.zig`
- `engines/vulkan_tf/src/gpu_dma_lifetime.zig`
- `engines/vulkan_tf/src/gpu_memory.zig`
- `engines/vulkan_tf/src/prefix_cache.zig`
- `engines/vulkan_tf/include/vulkan_tf.h`
- `engines/vulkan_tf/README.md`
- `engines/vulkan_tf/docs/memory-and-effort.md`
- root `.zig-version`, `LICENSE`, `AGENTS.md`, `CONTRIBUTING.md` and native contributor skill.

## 3. Existing KV ownership model

### 3.1 Paged KV pool

`paged_kv.zig` defines a `Pool` that owns sparse virtual K/V buffers and reference-counted physical pages:

- `Pool.active` maps virtual page positions to physical page IDs.
- `Pool.slabs` owns the backing Vulkan buffers.
- `Pool.refs` tracks references to physical page IDs.
- `Pool.free` recycles IDs whose reference count reaches zero.
- `Pool.acquire()` allocates backing in slabs of 16 pages when the free list is empty.
- `Pool.prepareWrite()` performs copy-on-write for shared pages and binds changed virtual mappings.
- `Pool.snapshot()` retains references to the selected active pages.
- `Pool.restore()` restores a saved page mapping while retaining its references.
- `Snapshot.deinit()` releases the references held by a snapshot.
- `Pool.destroy()` waits for the Vulkan context to become idle before freeing virtual buffers and backing slabs.

The page size is 256 tokens. The Inkling-2 model creates a pool with 16 buffers and one stripe per KV head; DSpark creates a separate pool shape. The two paths must not be conflated into one assumed layout.

### 3.2 Important identity distinction

A virtual page position (the token-range address) is not the physical page ID. A physical page ID is a reusable slot in a slab-backed pool, not a stable allocation identity.

The current `Pool` source has no externally visible per-page generation counter. An ID can return to `free` and later be reused. Consequently, exporting the raw `u32` page ID as SGF's permanent `ReplicaLocation` would create an ABA hazard: a delayed event could refer to a different allocation that reused the same ID.

Any future adapter must add or derive a monotonically fenced allocation generation for each physical page-slot lifetime. Its external identity must include the engine instance/pool generation, physical slot, and slot generation, and must preserve the corresponding logical token-page identity. Raw Vulkan handles and pointer values must not become public identities.

### 3.3 Releasing a page is not returning VRAM to the driver

When a page reference count reaches zero, the current pool returns its page ID to the internal free list. Backing memory is allocated in slabs and remains owned by the pool until pool destruction. Therefore page release means **reusable capacity inside TensorFold's pool**; it does not prove that device memory was returned to the Vulkan driver or made available to other processes.

SGF must report these as distinct resource effects. It must not count an internal page-slot recycle as a device-memory deallocation.

## 4. Synchronization and lifetime constraints

The Vulkan engine has a separate DMA lifetime tracker:

- `gpu_dma_lifetime.reserveWhere()` reserves ownership records before queue work and refuses operands already marked for release.
- `submittedWhere()` records buffers used by successful or uncertain submissions.
- `deferFree()` marks a buffer for release if it is still held by an outstanding transfer.
- `collect()` releases deferred buffers only after their timeline tick has been waited; it does not collect while submission state is uncertain.
- `gpu_memory.freeBuffer()` consults this deferred-free path.

Sparse binding is also submitted through the Vulkan queue and advances the context's timeline tick. The adapter must respect the engine's queue/timeline semantics and may not equate host-side reference-count zero with GPU-safe reuse unless the engine's synchronization contract explicitly establishes that ordering.

The first adapter must not call Vulkan free/unbind operations itself, bypass `Pool`, or maintain a second allocator. Only TensorFold's owner of the pool may perform page release, sparse rebind, deferred free, or slab destruction.

## 5. Existing prefix and slot eviction

Two separate native mechanisms are relevant:

- `prefix_cache.zig` maintains prefix-cache metadata and GPU state buffers for KV/GDN/Mamba-2, with LRU slot selection and GPU-buffer cleanup.
- `server_slots.zig` maintains sequential serving slots. A parked slot retains a `PrefixSnapshot`; evicting an unbound slot deinitializes that snapshot. On the paged-KV path, snapshots retain shared page references and the pool recycles pages only when all references are released.

This means APP-level eviction intent cannot directly free a page while TensorFold still has an active mapping or snapshot reference. The first integration should observe the engine's own slot/page lifecycle and preserve its existing LRU, session pinning, copy-on-write and snapshot rules. Any future SGF-selected victim must be translated into a request to the native slot owner, which performs the final eligibility check and the actual operation.

## 6. Public API gap

The current `vulkan_tf.h` C ABI exposes engine load/free, device/model information, generation, serving and conversion operations. It does not expose:

- paged-KV pool or page identities;
- active virtual-page mappings or reference counts;
- snapshot retain/release events;
- page-slot allocation generations;
- a proposal/validate/reclaim/commit lifecycle;
- a stable callback for page release after the relevant GPU timeline is safe.

The Zig pool API is internal to the Vulkan engine source. Therefore SGF-RS cannot safely implement a live adapter against the current public C ABI alone. A production integration requires a small upstream-supported observer/control seam in TensorFold; it must not scrape logs, infer pages from aggregate memory counters, or call private allocator internals through an ad hoc FFI.

## 7. Staged implementation path

### Stage A — read-only lifecycle instrumentation

Add a TensorFold-owned, read-only observer at the `Pool` boundary. It should report typed lifecycle records for:
- pool creation/destruction and pool generation;
- physical page-slot acquisition and reuse, with a new slot generation;
- virtual page binding/unbinding and logical token-page identity;
- reference-count transitions needed to explain sharing, without exposing raw handles;
- snapshot retain/restore/release;
- page becoming reusable only after the engine's queue/timeline rules permit it.

The observer must not call back into SGF while holding allocator locks or while partially mutating pool state. Define whether delivery is synchronous, buffered, or drained at a safe point, and make dropped/overflowed observations detectable. The observer is not allowed to mutate the pool.

### Stage B — SGF read-only projection

Implement the TensorFold-specific bridge in SGF-RS against the typed observer contract. Map:
- TensorFold runtime/pool generation to CoRE arena generation;
- logical token-page identity to `LogicalBlockId`;
- exact physical page-slot lifetime to `ReplicaLocation`;
- authoritative TensorFold lifecycle sequence to CoRE sequence.

The mapping must preserve multiple physical replicas and snapshot sharing. A page ID without its allocation generation is invalid. Stage B may populate `CoreReplicaResidencyState`, but it must not change TensorFold residency or make eviction decisions.

### Stage C — correlated eviction control

Only after Stages A and B are proven should a control API be designed. It must submit an exact `proposal_id` and target to the TensorFold page/slot owner, where the owner revalidates:
- matching pool and page-slot generations;
- current logical-to-physical mapping;
- all active and snapshot references;
- session pins and active requests;
- pending Vulkan sparse binds, DMA and timeline completion;
- the engine's own capacity and last-reference rules.

An accepted proposal is not a release. The native owner performs the operation and emits an authoritative release/reuse event only after the pool's own invariants are satisfied. SGF then consumes that event through `CoreReplicaResidencyState::apply_event`. If the page merely becomes reusable inside a slab, the event must say so; it must not claim driver-level VRAM was freed.

### Stage D — hardware qualification

Run TensorFold's host tests and Vulkan-device tests separately. The existing paged-KV device test is opt-in via `VULKAN_TF_TEST_PAGED_KV=1`. Qualify the exact target GPU, driver, Vulkan sparse-binding capabilities, timeline behavior, and model family. The upstream README currently describes AMD RDNA support; Android/Mali support remains unproven until the maintainer-supported build and device tests pass.

## 8. Required conformance tests

Before enabling control, tests must cover:
1. page-slot reuse increments generation and stale IDs cannot resolve to the new allocation;
2. virtual page identity remains distinct from physical page-slot identity;
3. parent/branch snapshots retain shared pages until the final reference is released;
4. copy-on-write allocates a distinct slot and preserves committed rows;
5. a page is not reported reusable before sparse-bind and DMA/timeline requirements are met;
6. pending or uncertain submissions prevent premature reuse/free;
7. active sessions and pinned slots cannot be evicted;
8. one page release preserves sibling pages and other snapshots;
9. repeated or ambiguous observer delivery is idempotently reconciled by sequence and identity;
10. observer overflow is detectable and repaired by a complete authoritative snapshot;
11. pool destruction invalidates the pool generation and all outstanding page identities;
12. a recycled page slot is not reported as device memory returned to the driver.

Host mocks may test mapping and event orchestration, but Vulkan-device tests are required for sparse binding and real queue/timeline lifetime guarantees.

## 9. Integration constraints

- Keep SGF-RS and TensorFold as independent repositories and projects.
- TensorFold is Apache-2.0; SGF-RS remains AGPL-3.0. Preserve license notices and avoid copying upstream implementation code into SGF-RS.
- Target the upstream `main` branch at a reviewed commit; do not base new work on the stale personal fork branch.
- Follow TensorFold's ATC/contributor workflow before any upstream source change. Public ATC check-ins require separate explicit authorization; do not publish them by default.
- Keep the first implementation sequential and narrowly scoped to the Vulkan paged-KV lifecycle. Do not start simultaneous CUDA/Metal adapters or couple this work to `TieredCache`.
- No MSI, Android, GPU or performance validation is implied by this source audit.

## 10. Upstream references

All references below are pinned to `0b01f68f79a7aad7ed65d1f6f4df717c4c5d0826`:

- [Vulkan engine README](https://github.com/ashhart/TensorFold/blob/0b01f68f79a7aad7ed65d1f6f4df717c4c5d0826/engines/vulkan_tf/README.md)
- [Paged KV pool](https://github.com/ashhart/TensorFold/blob/0b01f68f79a7aad7ed65d1f6f4df717c4c5d0826/engines/vulkan_tf/src/paged_kv.zig)
- [Inkling-2 pool construction and KV growth](https://github.com/ashhart/TensorFold/blob/0b01f68f79a7aad7ed65d1f6f4df717c4c5d0826/engines/vulkan_tf/src/inkling2_model_01.zig)
- [Prefix snapshots](https://github.com/ashhart/TensorFold/blob/0b01f68f79a7aad7ed65d1f6f4df717c4c5d0826/engines/vulkan_tf/src/inkling2_05.zig)
- [Server prefix lifecycle](https://github.com/ashhart/TensorFold/blob/0b01f68f79a7aad7ed65d1f6f4df717c4c5d0826/engines/vulkan_tf/src/server_inkling.zig)
- [Server slot eviction](https://github.com/ashhart/TensorFold/blob/0b01f68f79a7aad7ed65d1f6f4df717c4c5d0826/engines/vulkan_tf/src/server_slots.zig)
- [DMA lifetime tracking](https://github.com/ashhart/TensorFold/blob/0b01f68f79a7aad7ed65d1f6f4df717c4c5d0826/engines/vulkan_tf/src/gpu_dma_lifetime.zig)
- [Vulkan buffer memory API](https://github.com/ashhart/TensorFold/blob/0b01f68f79a7aad7ed65d1f6f4df717c4c5d0826/engines/vulkan_tf/src/gpu_memory.zig)
- [Public C ABI](https://github.com/ashhart/TensorFold/blob/0b01f68f79a7aad7ed65d1f6f4df717c4c5d0826/engines/vulkan_tf/include/vulkan_tf.h)
- [Memory and allocation notes](https://github.com/ashhart/TensorFold/blob/0b01f68f79a7aad7ed65d1f6f4df717c4c5d0826/engines/vulkan_tf/docs/memory-and-effort.md)
