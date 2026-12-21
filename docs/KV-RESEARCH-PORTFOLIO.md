# LEONES KV Research Portfolio and SGF-RS Relationship

**Status:** cross-project research map; dated source records remain authoritative for their own evidence.
**Last reconciled:** 2026-12-21.
**Purpose:** connect SGF-RS to the KV work recorded in LEONES without merging distinct algorithms, runtimes, or evidence classes.

## 1. Executive architecture map

The LEONES work spans several distinct dimensions of the KV problem:

| Dimension | Main question | Relevant line | SGF-RS relationship |
|---|---|---|---|
| Semantic memory | How can long history be represented with bounded resident state? | Siemens SGF paper; SGF-RS | Resident semantic field and exact-source orbital records |
| Exact KV representation | How many bytes are needed to encode native K/V? | KVarN K4V2; KV quantization studies | Compatibility/fidelity boundary only; no KVarN codec in SGF-RS |
| Attention traffic | Which KV entries must be read for this query? | QSA, Quest, sparse attention | Orthogonal to storage capacity and residency |
| Prefix reuse | Which previously computed exact prefix is reusable? | Native radix/paged caches in TensorFold, Strata, llm.asm | Observe native identity and prefix outcomes; never create a second allocator |
| Residency and eviction | Which inactive exact blocks remain reachable under a global budget? | CoRE / APP | Partial policy, identity, replay and simulation components |
| Persistence and restore | How can exact KV survive process/session lifecycle? | Strata snapshots, runtime-specific stores, FlashKV/MFlashKV research | Contract and metadata only; no generic exact-KV snapshot implementation |
| Transfer and tiering | How do blocks move between HBM, peer HBM, host and storage? | TensorFold tier manager, CoRE, BC-250 studies | State-machine and event models; no native transfer ownership |
| Measurement | Does a policy improve quality, TTFT, memory, or throughput? | LEONES benchmark/evidence protocol | Deterministic simulator and benchmark plan; real serving measurement remains a separate gate |

No single technique solves all seven dimensions. In particular, sparse attention does not necessarily reduce allocated KV memory; quantization does not decide which block to retain; a semantic centroid is not an exact page; and a residency directory does not define the encoded tensor format.

## 2. SGF: semantic representation and orbital recall

**Primary paper:** Siemens, [arXiv:2612.17084](https://arxiv.org/abs/2612.17084).
**LEONES records:** [SGF project dossier](https://github.com/robertosantosx2/LEONES/blob/main/docs/subprojects/SGF/README.md), [foundations review](https://github.com/robertosantosx2/LEONES/blob/main/docs/research/sgf-foundations-review-2026-12-15.en.md).

SGF-RS implements a bounded vector field and exact-source persistence prototypes. Its centroid attention is exact only for the identical-key special case; heterogeneous-key wells are approximate. The current recall baseline is lexical, not semantic. The write-gate receives caller-provided signals and is not a privacy classifier.

The paper's full model-facing K/V extraction, RoPE frame mapping, per-layer/head behavior, causal restore, GPU implementation and generation-quality evaluation are not implemented in SGF-RS.

## 3. CoRE / APP: coordinated exact-KV residency and rewrite-aware eviction

**Primary paper:** Ling et al., [arXiv:2612.16206](https://arxiv.org/abs/2612.16206).
**LEONES dossier:** [CoRE / APP research record](https://github.com/robertosantosx2/LEONES/tree/main/research/experiments/coordinated-kv-residency-adaptive-prefix-eviction-20261216).
**LEONES execution lane:** [issue #416](https://github.com/robertosantosx2/LEONES/issues/416).
**Research PR:** [LEONES PR #402](https://github.com/robertosantosx2/LEONES/pull/402).

CoRE coordinates logical exact-block identity and physical replicas across instance HBM and shared host memory. Its essential safety properties include source pinning, verified destination publication before source release, generation fencing, duplicate-first reclamation, and safe miss/recompute when directory state is unavailable.

APP observes prompt rewrites, identifies obsolete private suffixes beyond the longest common prefix, estimates return behavior, and ranks inactive candidates. Active/pinned blocks are never victims. Shared blocks require separate handling because no single session's return model represents shared demand.

The LEONES paper dossier is research-only and does not report an independent runtime implementation or benchmark. SGF-RS now contains an initial APP policy and deterministic simulator components, plus an in-process CoRE directory model and event/state projections. These are not a distributed directory, multi-process lease service, GPU page manager, or production eviction path.

### 3.1 SGF-RS implementation boundary

Implemented as research components:
- sgf-recall::app: rewrite/LCP-aware APP candidate ranking and return-time portfolio logic.
- sgf-cache: compatibility manifest, injected digest interface, chained prefix identity, in-process replica directory, pin accounting and transfer-commit primitives.
- sgf-bench: deterministic single-pool/tiered replay, CoRE/APP reconciliation and lifecycle validation.

Not implemented as production behavior:
- distributed consensus/leases or cross-process directory;
- runtime-owned native page allocation/release;
- asynchronous DMA or GPU transfer execution;
- real trace importer and serving benchmark;
- measured TTFT or quality benefit.

## 4. KVarN and Strata QSA: compressed exact-KV representation

**Upstream reference:** [huawei-csl/KVarN](https://github.com/huawei-csl/KVarN).
**LEONES design:** [K4V2 design and reference-test plan](https://github.com/robertosantosx2/LEONES/blob/research/strata-kvarn-k4v2-design-2026-12-14/docs/subprojects/Strata/KV-KVARN-K4V2-DESIGN-2026-12-14.md).
**Pinned upstream audit:** [Strata source audit](https://github.com/robertosantosx2/LEONES/blob/research/strata-kvarn-k4v2-design-2026-12-14/docs/subprojects/Strata/KV-KVARN-UPSTREAM-SOURCE-AUDIT-2026-12-16.md).
**Runtime contract proposal:** [KVarN v1 contract](https://github.com/robertosantosx2/LEONES/blob/research/strata-kvarn-k4v2-design-2026-12-14/docs/subprojects/Strata/KV-KVARN-RUNTIME-INTEGRATION-CONTRACT-V1-2026-12-16.md).
**Strata execution lane:** [LEONES issue #412](https://github.com/robertosantosx2/LEONES/issues/412).

The design investigates K4V2 storage for full-attention QSA layers. The recorded reference geometry uses D=256 and G=128. The audited Strata QSA page size is four cells, so one 128-token KVarN tile spans 32 logical QSA pages. The format is not a byte-compatible replacement for existing FP16/INT8/Q4_0/K8V4 streamed storage.

The design separates canonical packed tiles from FP16 sink and incomplete tail staging, preserves accepted-prefix semantics under speculative verification, and requires model-level generation commit and safe page-table publication. A partially decoded page must never become visible to attention.

The design record reports pinned CPU golden parity and native SM86 byte-parity evidence for the fixed D=256/G=128 fixture. This does **not** establish Strata runtime integration, model quality, or performance improvement. The master plan classifies the production integration lane as blocked pending current-main audit and storage/lifecycle proof. Do not describe the KVarN path as a production Strata backend.

The historical Strata audit also records KVarN work on LEONES/fork PRs #326–#374 and the evidence/coordination PRs #398, #399 and #411. Treat those PR states according to the dated master-plan and reconciliation records, not as proof that current upstream has accepted KVarN.

## 5. QSA, sparse attention and cache compression are separate

LEONES's [QSA/KV/ternary synergy map](https://github.com/robertosantosx2/LEONES/blob/main/projects/llm.asm-qwen4B/docs/MAPA_SINERGIAS_QSA_KV_TERNARY_2026-11-27.md) makes a critical distinction:

- QSA and related selectors reduce attention reads/computation by selecting relevant blocks.
- KVarN and other KV codecs reduce persistent bytes per stored K/V representation.
- Streaming/eviction reduces the set of retained entries, with a corresponding loss/retention trade-off.
- Hybrid attention changes which layers need a conventional KV cache at all.
- Weight quantization reduces model-weight storage, not KV storage.

A QSA indexer hit or sparse-attention speedup is not evidence that the full KV allocation shrank. Benchmarks must separately record allocated KV bytes, bytes read per decode step, selected pages, reconstruction work and output quality.

Related techniques in the LEONES map include Quest, DuoAttention, SnapKV, StreamingLLM, MInference, KIVI and TurboQuant-family work. They are comparison candidates, not SGF-RS dependencies or interchangeable algorithms.

## 6. Runtime-specific integration work

SGF-RS has three engine dossiers. Each preserves the runtime as the authority for native KV ownership.

### 6.1 TensorFold

**Adapter dossier:** [TENSORFOLD-ADAPTER.md](integrations/TENSORFOLD-ADAPTER.md).
**Runtime:** [ashhart/TensorFold](https://github.com/ashhart/TensorFold).
**LEONES context:** [TensorFold subproject record](https://github.com/robertosantosx2/LEONES/blob/main/docs/subprojects/TensorFold/README.md).

TensorFold has a prompt radix store, family KV pool, page/lease ownership and host/device tiering. Its inspected Vulkan path uses a 256-token page constant, but page geometry is family-specific and must be queried rather than assumed. SGF-RS has a host-side read-only projection model, not a live Vulkan observer or native bridge. TensorFold owns page tables, leases, pins, copies and reclaim.

### 6.2 Strata

**Adapter dossier:** [STRATA-ADAPTER.md](integrations/STRATA-ADAPTER.md).
**Runtime:** [Niko1221/Strata](https://github.com/Niko1221/Strata).
**LEONES context:** [Strata subproject record](https://github.com/robertosantosx2/LEONES/blob/main/docs/subprojects/Strata/README.md).

Strata uses conversation checkpoints and per-layer K/V reuse images, with prompt identity, unchanged-prefix extents, stage ownership and asynchronous copy lifetimes. SGF-RS's adapter is metadata-only. Pending image/live-checkpoint/layer copies and pinned shared-prefix checkpoints prevent APP candidacy. Strata remains the physical owner and must perform any release atomically across a complete checkpoint group.

### 6.3 llm.asm

**Adapter dossier:** [LLM-ASM-ADAPTER.md](integrations/LLM-ASM-ADAPTER.md).
**Runtime:** [alesha-pro/llm.asm](https://github.com/alesha-pro/llm.asm).
**LEONES mainstream trace:** [KVarN → llm.asm trace](https://github.com/robertosantosx2/LEONES/blob/main/docs/subprojects/Strata/KV-KVARN-LLM-ASM-MAINSTREAM-TRACE-2026-12-18.md).

The scheduler has 16-token physical pages, reference counts, COW and radix prefix sharing. Its Qwen4 consumer and persistent compressed-KV format are separate integration concerns. SGF-RS has a safe copied work-row adapter and checked page-major layout arithmetic, but no NASM producer, FFI, or executor hook. Never conflate llm.asm's 16-token pages with Strata QSA's four-cell pages or KVarN's 128-token canonical tile.

## 7. Persistence, tiering, multi-instance and hardware studies

LEONES also records adjacent investigations:

- **KV residency policy simulator:** [CPU-only deterministic simulator](https://github.com/robertosantosx2/LEONES/tree/main/research/experiments/kv-residency-simulator-20261216). It compares LRU with a coordinated/stale-prefix hypothesis. It is not a reproduction of CoRE/APP, does not model real CUDA/SSD latency, and does not prove thread-level races or runtime behavior.
- **BC-250 two-node and three-node KV/hot-swap plans:** [two-node experiment](https://github.com/robertosantosx2/LEONES/blob/main/docs/experimental/BC250-2N-DIRECT-LINK-KV-HOTSWAP-EXPERIMENT.md) and [three-node experiment](https://github.com/robertosantosx2/LEONES/blob/main/docs/experimental/BC250-3N-HOTSWAP-KV-EXPERIMENT.md). These are plans/hypotheses unless a later evidence record explicitly marks a run as executed. RPC distribution is not coherent shared memory; prefix reuse, KV transfer and hot swap are distinct.
- **FlashKV / MFlashKV and Mooncake:** named in the CoRE/APP research dossier as persistence/transfer or serving ecosystem candidates. They are not SGF-RS dependencies and have not been integrated by this project.
- **PHOTON/Lux and NEPENTHES:** adjacent research on retrieval, compression, prefetch, profiling and out-of-core execution. Keep their evidence status and ownership separate from exact-KV residency.

## 8. Canonical separation rules

1. **Semantic field != exact KV block.** A centroid has approximate fidelity and no native page identity.
2. **Orbital source record != KV snapshot.** Text/source persistence does not preserve tensor geometry, RoPE state, causal position, dtype or runtime ABI.
3. **KVarN codec != residency policy.** Compression changes representation; CoRE/APP changes where and how long exact blocks remain reachable.
4. **QSA != KV allocation reduction.** Sparse reads do not necessarily shrink persistent allocation.
5. **Prefix hit != arbitrary block hit.** Only a contiguous reachable prefix is reusable for a request.
6. **Logical identity != physical replica.** One logical block may have several physical copies; accounting must report both.
7. **Simulator != runtime.** Deterministic event replay cannot prove CUDA races, actual transfer latency or serving TTFT.
8. **Adapter != allocator.** SGF-RS proposes policy; the native engine confirms pins, transfers, generations and reclamation.
9. **Build/CI != model validation.** A passing Rust workspace does not validate an engine, GPU, model, or output quality.
10. **Paper result != local result.** Preserve attribution and experimental conditions.

## 9. Evidence labels and promotion gates

Use DESIGNED, SOURCE-AUDITED, IMPLEMENTED, UNIT-TESTED, SIMULATED, CI-VALIDATED, HARDWARE-VALIDATED, MODEL-VALIDATED, MEASURED, REVIEWED, and ACCEPTED precisely. These labels are not interchangeable.

A runtime integration is not eligible for promotion until it has:
- exact model/runtime/ABI compatibility identity;
- engine-owned pin and generation semantics;
- safe transfer publication and rollback;
- exact prefix and rewrite tests;
- lifecycle and concurrency/fault tests;
- independent quality checks;
- measured memory accounting and TTFT/throughput with complete manifests;
- comparison against LRU and the engine's native baseline;
- review and acceptance by the runtime maintainers.

## 10. Primary LEONES records

- [SGF research dossier](https://github.com/robertosantosx2/LEONES/blob/main/docs/subprojects/SGF/README.md)
- [SGF foundation review](https://github.com/robertosantosx2/LEONES/blob/main/docs/research/sgf-foundations-review-2026-12-15.en.md)
- [Strata project index](https://github.com/robertosantosx2/LEONES/blob/main/docs/subprojects/Strata/README.md)
- [Strata optimization master plan](https://github.com/robertosantosx2/LEONES/blob/main/docs/subprojects/Strata/STRATA-OPTIMIZATION-MASTER-PLAN-2026-12-16.md)
- [Strata evidence and benchmark protocol](https://github.com/robertosantosx2/LEONES/blob/main/docs/subprojects/Strata/STRATA-EVIDENCE-AND-BENCHMARK-PROTOCOL-2026-12-16.md)
- [Strata mainline reconciliation](https://github.com/robertosantosx2/LEONES/blob/main/docs/subprojects/Strata/STRATA-MAINLINE-RECONCILIATION-2026-12-20.md)
- [QSA/KV/ternary synergy map](https://github.com/robertosantosx2/LEONES/blob/main/projects/llm.asm-qwen4B/docs/MAPA_SINERGIAS_QSA_KV_TERNARY_2026-11-27.md)
- [Research project index](https://github.com/robertosantosx2/LEONES/blob/main/docs/research/RESEARCH-PROJECTS-INDEX.md)


## 11. Additional upstream coordination checkpoints

### Strata observer coordination — 2026-12-21

The SGF/Strata observer work is documentation-first and does not establish a native observer API:

- [Strata PR #36](https://github.com/robertosantosx2/Strata/pull/36) merged a read-only checkpoint observer contract. It requires value-only snapshots, an engine-owned generation, monotonic sequence, complete stage groups, and no buffer bytes, pointers, device handles or ownership transfer.
- [Strata PR #37](https://github.com/robertosantosx2/Strata/pull/37) merged the owner/synchronization audit. It records that ConversationCache is stack-owned in the generation/serving scope, has no internal mutex or snapshot publication mechanism, and that a synchronous owner-thread copy is the safe initial observation point. A restart-safe generation source remains a maintainer decision.
- [Strata PR #35](https://github.com/robertosantosx2/Strata/pull/35) remains Draft at its 2026-12-21 checkpoint. Its integration branch requires a rebase/port onto the latest upstream main before it can be treated as current-main integration. The PR explicitly says the SGF observer RFC/owner audit are documentation-only and no runtime observer API is introduced.

These PRs do not validate native observer production, runtime integration, GPU execution, cache-quality parity or performance.

### TensorFold upstream cache roadmap

[TensorFold issue #2444](https://github.com/ashhart/TensorFold/issues/2444) is an upstream roadmap proposal for converging family-specific page owners, KV pool and radix prompt-cache contracts. It is broader than SGF and is not an accepted SGF observer API. SGF-RS must continue to consume TensorFold-owned identity, page, lease, pin and generation information rather than introducing a competing allocator.

### BC-250 transport and multi-node studies

The LEONES two-node and three-node experiments discuss RPC, prefix reuse, KV persistence/hot swap, direct Ethernet links and possible later DMA/RDMA work. These are independent experimental plans unless a specific later run record says otherwise. MCDMA is a hardware/software-specific reference, not evidence that USB or generic BC-250 links provide shared memory or RDMA. RPC distributes work and data; it does not create coherent shared memory.



## 12. LEONES execution control plane and complete KV workstream references

The LEONES Strata master plan deliberately divides the memory system into independently owned workstreams. SGF-RS must consume their published contracts; it must not become a second Strata scheduler, allocator, page table, expert ColdStore or telemetry stack.

### 12.1 Active Strata execution lanes

- [LEONES issue #412 — KVarN production runtime integration](https://github.com/robertosantosx2/LEONES/issues/412): KVarN K4V2 codec and tile lifecycle. The 128-token canonical tile maps to 32 Strata QSA pages of 4 tokens each; these geometries must not be conflated. The design requires accepted-prefix semantics, chunked prefill, CLOCK, snapshots, teardown and MTP/DFlash handling. CPU golden parity and isolated SM86 pinned-runtime evidence exist, but production Strata integration, model quality and end-to-end performance remain unproven.
- [LEONES issue #416 — live KV tiering and coordinated residency](https://github.com/robertosantosx2/LEONES/issues/416): exact logical-block residency, prefix reachability and eviction policy. It depends on #417 evidence gates and consumes KVarN's published representation contract; QSA owns live page residency and its page table.
- [LEONES issue #417 — unified observability, benchmark and compatibility gates](https://github.com/robertosantosx2/LEONES/issues/417): common evidence/run-manifest adoption. The protocol is archived in [PR #419](https://github.com/robertosantosx2/LEONES/pull/419); NEPENTHES is the existing evidence plane, not a reason to create a parallel telemetry stack.
- [LEONES issue #418](https://github.com/robertosantosx2/LEONES/issues/418) is the merged Strata master plan that owns lanes #412–#417. The plan keeps expert DMA, ColdStore, KV representation, KV residency, routing and Oracle observability distinct.

### 12.2 KVarN/QSA lifecycle and evidence trail

- [PR #398](https://github.com/robertosantosx2/LEONES/pull/398) records native SM86 mapped-pinned CUDA runtime PASS for a narrowly scoped test. It is not production Strata integration, graph-capture proof, multi-request concurrency, model-quality evidence or a performance result.
- [PR #399](https://github.com/robertosantosx2/LEONES/pull/399) records canonical tile leases held from publication through refill, page-table visibility and attention completion, with monotonic per-layer/tile generations and explicit drain before failed-refill retirement.
- [PR #411](https://github.com/robertosantosx2/LEONES/pull/411) records the integrated coordinator checkpoint and separates CPU-reference CI from physical CUDA evidence and production integration.
- [PR #437](https://github.com/robertosantosx2/LEONES/pull/437) defines the QSA accepted-prefix transaction, private tile preparation, all-layer commit and rollback contract.
- [PR #438](https://github.com/robertosantosx2/LEONES/pull/438) specifies the per-layer conversation snapshot adapter, legacy-format compatibility, selected-lane refill and separation from MTP draft-ring state.
- [PR #481](https://github.com/robertosantosx2/LEONES/pull/481) is the 2026-12-21 source/PR audit of current Strata KV mainline and upstream KVarN #10071. Its classification is SOURCE-AUDITED / REVIEWED; CUDA, quality and performance figures in that review remain upstream-author-reported, not LEONES measurements.
- The [KVarN K4V2 design](https://github.com/robertosantosx2/LEONES/blob/main/docs/subprojects/Strata/KV-KVARN-K4V2-DESIGN-2026-12-14.md) and [upstream source audit](https://github.com/robertosantosx2/LEONES/blob/research/strata-kvarn-k4v2-design-2026-12-14/docs/subprojects/Strata/KV-KVARN-UPSTREAM-SOURCE-AUDIT-2026-12-16.md) are the detailed design and source-trace entry points. Refresh source SHAs before implementation.

### 12.3 CoRE/APP research and deterministic simulation

- [LEONES PR #402](https://github.com/robertosantosx2/LEONES/pull/402) archives the CoRE/APP paper dossier for arXiv:2612.16206. [PR #435](https://github.com/robertosantosx2/LEONES/pull/435) indexes it from the Strata project.
- [LEONES PR #436](https://github.com/robertosantosx2/LEONES/pull/436) adds a deterministic CPU-only residency-policy simulator with per-instance VRAM caches, shared host cache, LRU baseline, experimental coordinated/stale-prefix policy, prefix rewrite and cancellation events, metrics and invariants.
- The simulator is not a CoRE/APP reproduction or a Strata runtime. It does not simulate thread-level concurrency, DMA completion, fairness/starvation, SSD latency, snapshots, KVarN tiles, model quality, TTFT or throughput.
- [Upstream Strata PR #9035](https://github.com/Niko1221/Strata/pull/9035) is the live KV-tiering proposal; [upstream #8512](https://github.com/Niko1221/Strata/issues/8512) is a related design reference. Keep live attention-time tiering separate from snapshot persistence and shared-prefix caching.

### 12.4 llm.asm paged-KV and contribution portfolio

- [LEONES issue #426](https://github.com/robertosantosx2/LEONES/issues/426) executes the [llm.asm contribution master plan PR #425](https://github.com/robertosantosx2/LEONES/pull/425).
- [PR #452](https://github.com/robertosantosx2/LEONES/pull/452) traces upstream paged-KV PRs #70/#107 and Qwen4 consumer #419, records the 16-token scheduler page geometry and opaque K/V payload boundary, and rejects duplicate scheduler/CLOCK/QSA work.
- [PR #453](https://github.com/robertosantosx2/LEONES/pull/453) corrects the distinction between the scheduler already present on main and the still-proposed Qwen4 two-slot consumer in upstream #421.
- Historical SGF-RS/llm.asm adapter PRs #117–#129 and llm.asm fork PRs #14–#21 are integration checkpoints, not evidence that native K/V allocation, COW, transactional commit or a transformer backend are complete. The current master plan requires those native lifecycle gates before production integration.

### 12.5 Related but separate memory domains

- [LEONES issue #413](https://github.com/robertosantosx2/LEONES/issues/413) tracks Adaptive DMA lifetime/fences and segmented GGUF mmap. It is expert-weight transfer work, not KV page residency.
- [LEONES issue #415](https://github.com/robertosantosx2/LEONES/issues/415) tracks GGUF ColdStore source safety and managed trunk. Expert-weight storage must not be routed through KVarN or the KV page cache.
- These lanes may share generic lessons about leases, cancellation, generations, bounded staging and evidence manifests, but they must retain distinct payload descriptors, owners and accounting.

### 12.6 Evidence and implementation labels

Use the LEONES protocol to keep the following claims separate: SOURCE-AUDITED, REVIEWED, BUILD-PASSED, UNIT-TESTED, RUNTIME-TESTED, SEMANTICALLY-VALIDATED, BENCHMARKED, QUALITY-MEASURED, CI-VALIDATED and UPSTREAM-ACCEPTED. A paper result, simulator, host model, isolated CUDA test, fork PR, upstream PR and merged runtime change are different evidence classes. Never promote one class into another by wording alone.


## 13. Wider LEONES KV, attention and memory research index

The portfolio is not limited to Strata. The LEONES [research project index](https://github.com/robertosantosx2/LEONES/blob/main/docs/research/RESEARCH-PROJECTS-INDEX.md) and [QSA/KV/ternary synergy map](https://github.com/robertosantosx2/LEONES/blob/main/projects/llm.asm-qwen4B/docs/MAPA_SINERGIAS_QSA_KV_TERNARY_2026-11-27.md) track adjacent memory and attention work. The following references are research candidates and comparison baselines, not implemented SGF-RS features.

### 13.1 Attention selection and sparse reads

- **QSA**: learned/query-conditioned block selection; reduces attention reads and compute, not necessarily KV allocation.
- **Quest**: query-aware page selection using key extrema; retains the full KV cache and reduces read traffic.
- **MInference**: dynamic sparse-attention patterns, especially for prefill.
- **DuoAttention**: retrieval versus streaming head roles; may change both read traffic and retained memory, subject to head calibration.
- **SnapKV**: prompt-time KV selection/compression; future retrieval quality must be measured.
- **StreamingLLM**: attention sinks plus recent window for stable streaming, without arbitrary full-history recovery.
- **SCBench**: lifecycle-oriented evaluation candidate spanning KV generation, compression, retrieval and loading.

These approaches solve different problems. A selector should be compared on bytes read and attention-output error; a cache compressor/evictor should be compared on bytes resident and future retrieval/quality. Do not use tokens/s alone as a correctness proxy.

### 13.2 KV representation and quantization candidates

- **KIVI**: asymmetric low-bit K/V quantization with residual buffering.
- **TurboQuant / TurboQuant+**: rotation/codebook-based KV compression, asymmetric K/V handling and possible attention-guided V dequantization.
- **llama.cpp TurboQuant fork**: runtime-integration reference, not a dependency or code source to copy.
- **DifferentialKV, Shard and Project Zero**: community research leads recorded in the LEONES synergy map. Their source, revision, license and reproducibility must be audited before adoption; an unverified repository URL is intentionally not asserted here.

KVarN is a separate codec line with its own canonical tile and QSA publication contract. These alternatives should be benchmarked against common baselines, not merged into a generic “KV compression” label.

### 13.3 Hybrid recurrent/attention architectures and model co-design

- **Gated DeltaNet** and hybrid architectures can reduce the number of layers whose state grows as a conventional attention KV cache. They change model architecture/state representation and are not interchangeable with cache compression.
- **Bonsai/QSA and ternary-weight studies** combine compact weights, indexers and specialized kernels. Their published or community-reported profiles are not transferable to the MSI or SGF-RS without matching hardware, model, quantization and evaluation.
- **MTP/DFlash** is a speculative decoding axis. Keep draft-ring state and acceptance/rejection semantics separate from KVarN canonical tiles and ordinary attention KV snapshots.

### 13.4 Runtime and evidence planes

- **TensorFold**: CUDA memory management, local inference runtime and native allocation/page ownership; SGF-RS integration must remain an adapter over its published interfaces.
- **NEPENTHES**: LEONES telemetry and benchmark infrastructure for CPU/GPU, memory, KV cache, MoE, energy, per-token latency, traces and OTLP. Reuse its canonical index and campaign records rather than creating a second evidence system: [NEPENTHES master index](https://github.com/robertosantosx2/LEONES/blob/main/research/moe/tandem.cpp/NEPENTHES-INDEX.md) and [campaign index](https://github.com/robertosantosx2/LEONES/blob/main/research/moe/tandem.cpp/NEPENTHES-CAMPAIGNS.md).
- **Atomic Chat / ODS Inference Fabric**: adjacent lifecycle/provider orchestration research. Treat it as a control-plane integration question, not as a KV allocator or a cache implementation.
- **FreeToken / MoE efficiency** and TensorFold MoE studies are adjacent because expert placement competes for memory bandwidth and capacity, but expert weights are not KV state.

### 13.5 Combination hypotheses to test independently

1. QSA + KV quantization: fewer blocks read and fewer bytes per block; measure selector recall and dequantization overhead separately.
2. QSA + attention-gated V dequantization: avoid redundant selection and ensure both components share one consistent block/lane index set.
3. MInference + QSA: prefill sparse patterns versus decode-time block selection.
4. Quest + SCBench: query-aware selection evaluated on retrieval-heavy and multi-turn workloads.
5. DuoAttention + QSA: apply block selection to retrieval heads while retaining sink/window policy for streaming heads; requires head calibration.
6. Gated DeltaNet + QSA: reduce conventional KV-growing layers while selecting reads in remaining attention layers.
7. KVarN + QSA: compressed canonical representation plus selected-lane reconstruction, gated by the KVarN accepted-prefix and publication contract.
8. CoRE/APP + QSA: residency and eviction policy coordinated with attention reachability without replacing the engine scheduler.
9. MTP/DFlash + KV lifecycle: test speculative acceptance/rejection and rollback without mixing draft state with committed KV identity.

Each combination is a hypothesis until a controlled baseline, correctness gate and reproducible evidence manifest demonstrate benefit. Record resident bytes, bytes read, bytes transferred, staging, scratch, page-table overhead, latency, throughput and quality separately.
