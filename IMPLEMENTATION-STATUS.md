# SGF-RS implementation status

**Latest GitHub validation:** [SGF-RS CI run #51303136154](https://github.com/robertosantosx2/sgf-rs/actions/runs/51303136154) passed on the exact current `main` commit `e110d78872d779472f3c3f01a107575b244e6ab9` (2026-12-23). The workflow checks formatting, Clippy, workspace tests, rustdoc, release build, Phase 1 YAML/schema/harness checks, and MSI-script syntax.

**Validation boundary:** this is GitHub Actions CI evidence only. No MSI transcript, GPU/runtime inference, hardware measurement, model-quality evaluation, or performance benchmark is claimed for this checkpoint.

**Authoritative checkpoint:** 2026-12-23  
**Repository:** `robertosantosx2/sgf-rs` · branch `main`  
**Main checkpoint:** `e110d78872d779472f3c3f01a107575b244e6ab9`  
**Workspace:** ten crates.

## Current mainline snapshot — 2026-12-23

- **Merged PR #191:** adds deterministic time-weighted resource occupancy accounting for RAM, VRAM, and storage, reported as byte-ticks. Sampling uses strictly increasing logical timestamps and piecewise-constant, right-continuous occupancy integration.
- **Merged PR #194:** clarifies and tests peak provenance. A resource snapshot's peak preserves the source ledger's historical high-water mark, which may predate the first timeline sample.
- **Merged PR #195:** polishes the Phase 2 simulator workstream contract and links it to the deterministic replay event contract.
- **Phase 2 event contract:** [PHASE2-DETERMINISTIC-REPLAY-EVENT-CONTRACT-2026-12-23.md](docs/PHASE2-DETERMINISTIC-REPLAY-EVENT-CONTRACT-2026-12-23.md) specifies a versioned JSONL event envelope and deterministic validation rules. It is an implementation contract, not evidence that the full event-driven simulator is complete.
- **Latest post-merge CI:** run [#51303136154](https://github.com/robertosantosx2/sgf-rs/actions/runs/51303136154) passed on this exact `main` SHA.
- **Open SGF-RS PRs:** none at this checkpoint.
- **Strata adapter:** metadata-only checkpoint/stage model. It does not read native Strata cache state or release storage.
- **TensorFold adapter:** host-side read-only projection model. No live Vulkan observer or native bridge is claimed.
- **llm.asm adapter:** pointer-free metadata/work-row model. No SGF native producer or live executor integration is claimed.
- **Runtime boundary:** SGF-RS remains a host-side prototype and simulator. It does not extract real model K/V, implement exact causal KV restoration, provide GPU kernels, or demonstrate generation-quality or performance parity.

## Next gates

1. Implement the Phase 2 simulator incrementally against the versioned event contract; keep policy, CoRE/APP, KVarN, and QSA as independent ablation dimensions.
2. Preserve transactional trace validation, deterministic ordering, explicit overflow errors, and trace/config/simulator provenance.
3. Keep engine adapters metadata-only until native ownership, synchronization, and instrumentation contracts are agreed and tested.
4. Run and record the full local STRICT validation sequence on an exact current-main checkout before claiming MSI **STRICT-VALIDATED**. The GitHub CI result above does not substitute for that evidence.

## Historical checkpoint — 2026-12-20

The earlier checkpoint recorded merged PRs [#158](https://github.com/robertosantosx2/sgf-rs/pull/158), [#159](https://github.com/robertosantosx2/sgf-rs/pull/159), and [#160](https://github.com/robertosantosx2/sgf-rs/pull/160), covering stage-local pending image/live-checkpoint copies, APP candidacy blocking, and cross-repository integration evidence. Its CI run [#50681376582](https://github.com/robertosantosx2/sgf-rs/actions/runs/50681376582) and main SHA `966d58a82addee8b3faa53d328395fb420168494` are historical and must not be attributed to the current revision.

### Strata checkpoint semantics

The adapter reports checkpoint metadata and conservative eligibility only:
- `pending_image_copy`, `pending_live_checkpoint_copy`, and any per-layer `pending_copy` prevent APP candidacy.
- Pending state belongs to its individual stage; one stage may finish copying before another.
- A pending copy is not evidence that a resource is reclaimable.
- No pointer, GPU handle, buffer ownership, or release authority crosses into SGF-RS.

## Delivered

- Ten-crate Cargo workspace: core, field, store, recall, cache, bench, CLI, engine-observer, engine-llm-asm and engine-strata.
- Rust 1.96.1 toolchain pin; declared MSRV 1.91.
- No third-party Rust dependencies; `unsafe` forbidden at workspace and crate level.
- Validated session IDs and non-empty half-open token ranges.
- FIFO exact recent window bounded by record count and payload bytes, with checked byte accounting and rejection before mutation on overflow.
- Append-only orbital store with versioned framing, FNV-1a accidental-corruption check, reopen validation, distinct `CorruptData` versus filesystem `Io` errors, and pre-allocation frame-size rejection.
- Transactional append path: failed writes/syncs attempt truncation and sync back to the original file length; rollback failure preserves both error contexts.
- Regression tests for truncated headers, frame bodies and checksums, oversized frames, empty malformed frames, and partial append rollback.
- Exact-source ingest and store inspection CLI.
- Fixed-capacity vector semantic field: weighted centroids, mass, representative positions, pooled scalar dispersion, deterministic merge cost, provenance union and stable-softmax attention with log-mass correction.
- Merge-cost overflow saturates at `f64::MAX`; extreme finite-vector attention has regression coverage.
- Field ingestion preflights total represented mass before a capacity-triggered merge; failed overflow leaves state unchanged.
- 257-observation deterministic replay test checking slot bounds, mass conservation, provenance conservation and identical merge outcomes.
- Deterministic lexical recall ranking with distinct normalized query terms; repeated query terms cannot inflate a score.
- Initial rewrite-aware Adaptive Prefix Portfolio (APP) policy in `sgf-recall`: LCP rewrite detection, obsolete private suffix tracking, eight relative-position retention estimates, per-session/global request and wall-clock return moments, E0/E1/E2 shadow reward selection, private-tail scoring, and obsolete-first arbitration between private tails and a caller-supplied shared-LRU candidate.
- Exact-KV residency primitives in `sgf-cache`: opaque caller-supplied namespace/prefix digests, logical block identities, multi-replica directory entries, pin counts, duplicate-HBM-only reclamation, last-copy protection, source-pinned generation-fenced transfer commit, and prefix-closed reachability.
- Canonical APP-side CoRE residency projection in `sgf-bench`: snapshots and committed lifecycle events share one generation/sequence fence; transfer destinations publish only after commit, source replicas retire only after confirmed eviction, and runtime shutdown invalidates generation-scoped handles.
- Deterministic single-pool prefix-cache simulator in `sgf-bench`: independent per-instance LRU versus a coordinated global logical-residency pool; reports prefix-hit blocks, recomputed blocks, full-prefix hits and evictions.
- Three-tier `TieredCache` simulator for local HBM, peer HBM and shared host: prefix-closed lookup, peer/host promotion, host drop only after successful local promotion, duplicate-peer-HBM-first reclamation, per-tier counters and caller-defined abstract costs; retains LRU baseline and supports APP-driven obsolete/private/shared victim selection for local and host eviction.
- Seeded synthetic agentic trace generator: interleaved sessions, shared leading blocks, private suffix growth, periodic rewrites, short-output and think-time metadata; paired replay against single-pool LRU/coordinated baselines and three-tier LRU/APP policies.
- Caller-supplied write gate with sensitive-by-default rejection; score accumulation uses `f64` and saturates at `f32::MAX`.
- Synthetic full-attention reference, reusable `evaluate_field_attention` evaluator, maximum absolute error and MSE metrics, and payload-only memory accounting.
- Architecture, algorithm, semantic-field, storage-format and benchmark protocol documentation.
- Beautiful Rust mandatory policy, CI enforcement and daily GitHub audit automation.
- Low-impact CPU-only MSI validation script at `scripts/msi_validate.sh`.

## Parallel development PRs completed

All five PRs below were independently reviewed, corrected where rustfmt found formatting differences, and squash-merged after their full required CI checks passed:

- [PR #9 — finite semantic-field merge costs](https://github.com/robertosantosx2/sgf-rs/pull/9), CI run [#49272362965](https://github.com/robertosantosx2/sgf-rs/actions/runs/49272362965).
- [PR #10 — deterministic field-attention evaluator](https://github.com/robertosantosx2/sgf-rs/pull/10), CI run [#49272919633](https://github.com/robertosantosx2/sgf-rs/actions/runs/49272919633).
- [PR #11 — distinct lexical query terms](https://github.com/robertosantosx2/sgf-rs/pull/11), CI run [#49272853960](https://github.com/robertosantosx2/sgf-rs/actions/runs/49272853960).
- [PR #12 — finite write-gate scores](https://github.com/robertosantosx2/sgf-rs/pull/12), CI run [#49272803251](https://github.com/robertosantosx2/sgf-rs/actions/runs/49272803251).
- [PR #13 — malformed storage-frame boundaries](https://github.com/robertosantosx2/sgf-rs/pull/13), CI run [#49272809695](https://github.com/robertosantosx2/sgf-rs/actions/runs/49272809695).

Each listed run passed formatting check, MSI script syntax validation, Clippy with warnings denied, workspace tests, rustdoc and release build. The initial rustfmt failures were corrected on their respective branches before merge.

Earlier robustness work is documented in [PR #3](https://github.com/robertosantosx2/sgf-rs/pull/3) through [PR #8](https://github.com/robertosantosx2/sgf-rs/pull/8).

A separate local MSI CPU-only validation passed at commit `92995f67a83de52c38508143a008990910837761`. That is historical baseline evidence, not a fresh hardware validation of the later PRs. The parallel PRs were validated through GitHub Actions; no model or GPU workload was run.

## Multi-instance agentic KV implementation

The CoRE/APP research and design remain documented in [research/CORE-APP-REVIEW.md](research/CORE-APP-REVIEW.md), [docs/MULTI-INSTANCE-KV-RESIDENCY.md](docs/MULTI-INSTANCE-KV-RESIDENCY.md), [docs/ADAPTIVE-PREFIX-PORTFOLIO.md](docs/ADAPTIVE-PREFIX-PORTFOLIO.md), and [docs/AGENTIC-KV-TRACE-BENCHMARK.md](docs/AGENTIC-KV-TRACE-BENCHMARK.md). Initial pure-Rust components now exist:
- `sgf-cache`: in-process exact-KV directory, per-replica pins, duplicate-HBM reclamation, transfer-safe last-copy protection, explicit unpinned final-copy eviction, and source-pinned generation-fenced destination publication; regression tests cover stale generations and pinned duplicate reclamation.
- `sgf-recall::app`: rewrite-aware APP statistics and victim arbitration over caller-supplied candidates; `sgf-bench::tiered` constructs candidates and simulates APP-driven local/host eviction.
- `sgf-bench::simulator`: unit-capacity per-instance LRU versus coordinated logical residency.
- `sgf-bench::tiered`: local/peer/host block simulator with abstract transfer/recompute cost units; APP-aware local and host eviction plus an LRU baseline.
- `sgf-bench::traces`: deterministic synthetic interleaved agentic traces and paired replay for single-pool LRU/coordinated baselines and three-tier LRU-versus-APP policies; think-time metadata feeds APP's wall-clock model.

See [Agentic KV simulator usage](docs/AGENTIC-KV-SIMULATOR.md) for APIs, reproducibility and exact limits. APP and the tiered simulator now share a synthetic event-replay path. The CoRE directory and transfer transactions remain separate models and are not yet wired into that event engine. No component moves tensors, implements a distributed directory/runtime connector, replays real public agent traces, or measures TTFT. Paper results remain external and unreproduced.

Recent implementation work was reviewed and squash-merged in [PR #32](https://github.com/robertosantosx2/sgf-rs/pull/32), [PR #33](https://github.com/robertosantosx2/sgf-rs/pull/33), [PR #34](https://github.com/robertosantosx2/sgf-rs/pull/34), and [PR #36](https://github.com/robertosantosx2/sgf-rs/pull/36). PR #35 was closed as superseded by rebased PR #36.

## Recent parallel simulator PRs

- [PR #49 — APP only selects resident obsolete candidates](https://github.com/robertosantosx2/sgf-rs/pull/49).
- [PR #50 — explicit unpinned final-replica eviction](https://github.com/robertosantosx2/sgf-rs/pull/50).
- [PR #51 — APP-aware tiered HBM/host eviction](https://github.com/robertosantosx2/sgf-rs/pull/51).
- [PR #52 — prefix simulator occupancy and ordering invariants](https://github.com/robertosantosx2/sgf-rs/pull/52).
- [PR #53 — paired APP/LRU three-tier synthetic trace replay](https://github.com/robertosantosx2/sgf-rs/pull/53).
- [PR #54 — CoRE replica generation and pinning invariants](https://github.com/robertosantosx2/sgf-rs/pull/54).

All six PR heads passed the complete BeautifulRust GitHub Actions workflow before squash merge. No MSI/model/GPU validation was performed for this batch.

## Unified CoRE/APP residency integration

- [PR #103 — canonical shared snapshot/lifecycle residency fence](https://github.com/robertosantosx2/sgf-rs/pull/103), squash-merged as `3865c7f`; full GitHub Actions validation passed in [run #49516179536](https://github.com/robertosantosx2/sgf-rs/actions/runs/49516179536).
- [PR #104 — compose CoRE event replay with unified APP residency](https://github.com/robertosantosx2/sgf-rs/pull/104), squash-merged as `6f65740`; full GitHub Actions validation passed in [run #49517352998](https://github.com/robertosantosx2/sgf-rs/actions/runs/49517352998).
- The event adapter now reconciles authoritative snapshots at prompt observations and consumes committed replica publication, transfer commit, and confirmed eviction events through one canonical projection. Aborted transfers do not publish destinations; runtime shutdown resets residency handles.
- This remains a deterministic, single-process metadata simulator. It does not move tensors, drive a native allocator, implement a distributed directory, or demonstrate runtime/TTFT gains.

## Not yet demonstrated

Model K/V adapter, RoPE integration, real-model attention equivalence, hardware profiling, model-quality experiment and TensorFold integration have **NOT BEEN RUN**. The vector semantic field is not an attention implementation for a real model.

## Known limitations

- FNV-1a detects accidental corruption; it is not cryptographic authentication.
- The store has no encryption, deletion, compaction, index, multi-process writer protocol or crash-tail recovery after sudden process/power loss. The append rollback covers reported write/sync errors when rollback itself succeeds.
- Semantic merge is O(slot_count²), uses explicit heuristic weights, and stores scalar dispersion rather than full covariance.
- Representative positions are weighted means; there is no RoPE frame mapping.
- Lexical recall remains substring-based, not semantic retrieval; distinct terms are counted once.
- Write-gate signals are caller-supplied and do not provide privacy classification.
- No K/V extraction, exact causal KV restoration, GPU kernel or model adapter exists.
- CoRE directory consistency is modeled only in-process; no distributed leases, fencing service, sharded owner protocol, durable metadata or restart reconciliation exists. The transfer model is single-threaded and caller-managed.
- `sgf-cache::identity` now provides a versioned canonical compatibility manifest and domain-separated chained-prefix serialization. It delegates the 256-bit digest operation to an injected provider; no concrete cryptographic algorithm is bundled or independently audited.
- APP is an initial policy component: callers must report shared-block transitions and provide current private/shared candidates. `forget_unresident` retires APP bookkeeping only after confirmed logical eviction; it does not manage full shadow cache allocations, admission reservation, serving-layer block ownership, active-pin exclusion or physical eviction.
- The single-pool simulator uses abstract block identities and capacities. The separate tiered simulator uses abstract caller-supplied cost units; neither models network topology, directory RPC, concurrency, in-flight transfer overlap, bytes-per-block, or measured latency.
- The synthetic trace generator is not a real trace importer. Its paired replay currently compares only per-instance LRU and the coordinated single-pool policy; it does not yet replay APP or the tiered simulator as one combined experiment.

## Recent parallel implementation PRs

- [PR #32 — pin-aware CoRE replica reclamation and transfer commit](https://github.com/robertosantosx2/sgf-rs/pull/32).
- [PR #33 — APP obsolete-first private/shared victim selection](https://github.com/robertosantosx2/sgf-rs/pull/33).
- [PR #34 — local/peer/host tiered simulator](https://github.com/robertosantosx2/sgf-rs/pull/34).
- [PR #36 — reproducible interleaved synthetic agentic traces](https://github.com/robertosantosx2/sgf-rs/pull/36).
- [PR #45 — versioned canonical compatibility manifests](https://github.com/robertosantosx2/sgf-rs/pull/45), merged after full CI passed.
- [PR #46 — align benchmark runtime targets](https://github.com/robertosantosx2/sgf-rs/pull/46).
- [PR #47 — APP bookkeeping retirement after confirmed logical eviction](https://github.com/robertosantosx2/sgf-rs/pull/47).

All four PR heads passed the full GitHub Actions validation pipeline. Their post-merge main runs are tracked separately; no MSI/model/GPU validation was performed for this batch.

## Gate to hardware/model work

The current core-only changes have passed the full GitHub CI pipeline on their PR heads. Hardware/model integration remains a separate gate and must be justified by a concrete adapter or performance question; routine correctness changes should continue to use GitHub CI first.


## Runtime integration preparation — TensorFold, Strata and LLM.asm

LEONES main was inspected at `919d578fce4b629c79ef8716ed154c10cfacf89e` and the native runtime source trees were checked to map the actual cache ownership/lifecycle boundaries. The work is tracked in:

- [Engine-neutral integration architecture](docs/ENGINE-INTEGRATION-ARCHITECTURE.md): SGF policy/control plane, compatibility manifest, lifecycle events, CoRE/APP composition and correctness gates.
- [TensorFold adapter dossier](docs/integrations/TENSORFOLD-ADAPTER.md): prompt radix identity, KV pool leases, host/device frame tickets, generation and pins.
- [Strata adapter dossier](docs/integrations/STRATA-ADAPTER.md): conversation checkpoints, per-layer KV reuse, unchanged-prefix extent, pinned shared checkpoints and stage-atomic ownership.
- [LLM.asm adapter dossier](docs/integrations/LLM-ASM-ADAPTER.md): native 16-token pages, radix publish/match/eviction, physical refs, slot versions and NASM-side observer boundary.

**Scope correction:** vLLM and Mooncake are not integration targets. Each engine remains the owner of its native KV storage; SGF supplies policy and coordination only. Cross-engine KV tensor reuse is disabled.

**Evidence boundary:** these dossiers are source-verified designs only. No engine repository was modified, no adapter/hook/FFI was implemented, and no model, GPU, MSI, TTFT or native runtime validation was run. The compatibility manifest and canonical digest are implemented, and PRs #103–#104 now compose CoRE events with the unified APP residency projection. The next code gate is an observer-only adapter for one engine at a time; start with LLM.asm's native page/radix lifecycle, without allocation or tensor movement, before considering any operational hook.


## Execution checkpoint — 2026-12-16

### Integrated on main

- [PR #111 — read-only TensorFold pool projection model](https://github.com/robertosantosx2/sgf-rs/pull/111), squash-merged as `80189b7`. The initial formatting failure was limited to excess blank lines at the end of `tensorfold_projection.rs`; after correction, the complete CI workflow passed in [run #49746976390](https://github.com/robertosantosx2/sgf-rs/actions/runs/49746976390).
- [PR #112 — LLM.asm observer-only adapter contract](https://github.com/robertosantosx2/sgf-rs/pull/112), squash-merged as `e944db0`. The scheduler ABI was subsequently integrated upstream by [llm.asm PR #14](https://github.com/robertosantosx2/llm.asm/pull/14), squash commit `3522596a2c73af16fede0ddc2e085dd97a8d3b07`.
- [PR #113 — safe LLM.asm observer codec and replay](https://github.com/robertosantosx2/sgf-rs/pull/113), squash-merged as `37a9a8e`; full formatting, MSI-script syntax, Clippy, workspace tests, rustdoc and release build passed in [run #49747318866](https://github.com/robertosantosx2/sgf-rs/actions/runs/49747318866).

### New observer crate

The workspace now includes `sgf-engine-observer`. It provides a dependency-free 68-byte v1 little-endian event codec, deterministic offline replay with generation/sequence fencing and exact work correlation, and a bounded standard-library telemetry queue. The queue uses `try_send`, never waits for consumer capacity, and counts full/disconnected drops. These are offline primitives only: there is no FFI, scheduler hook, runtime transport, allocator operation, KV pointer, or tensor access.

### TensorFold projection boundary

`sgf-cache::tensorfold_projection` now models a read-only pool observer stream, including pool and slot generations, logical page mappings, COW, retained snapshots, reuse, and authoritative snapshot reconciliation. It is a host-side projection model, not a live TensorFold Vulkan adapter. It does not instrument TensorFold, observe real allocations, move tensors, or prove runtime performance.

### Current open work

- Native LLM.asm integration is the next Strata gate. `01-qwen3-inference/main.asm::run_tokens` currently runs token-by-token prefill/decode via `transformer_forward`; the paged scheduler is isolated in `00-engine/runtime/scheduler`. Its `sb_complete` appends caller-provided IDs and opaque KV records, so current contiguous model KV storage cannot be silently substituted. Define a scheduler-backed executor/KV ownership design and tests before adding FFI or changing inference behavior.
- [PR #114 — bounded non-blocking observer telemetry queue](https://github.com/robertosantosx2/sgf-rs/pull/114), squash-merged as `8223f83`; the full CI workflow passed in [run #49747971865](https://github.com/robertosantosx2/sgf-rs/actions/runs/49747971865) and [run #49747980752](https://github.com/robertosantosx2/sgf-rs/actions/runs/49747980752). The queue is a standalone offline primitive, not a native runtime producer or process transport.
- The upstream paged-KV scheduler ABI is integrated in llm.asm [PR #14](https://github.com/robertosantosx2/llm.asm/pull/14), squash commit `3522596a2c73af16fede0ddc2e085dd97a8d3b07`. SGF-RS [PR #117](https://github.com/robertosantosx2/sgf-rs/pull/117) is squash-merged as `7e97f8b5c87ffe893400c33ec5c013e5d197bda6`; its two GitHub Actions runs passed formatting, MSI script syntax, Clippy, tests, rustdoc and release build. It adds only a safe, metadata-only 24-byte scheduler work-row mapping; no native executor hook is installed.
- TensorFold still requires upstream agreement on read-only lifecycle instrumentation and a real Vulkan validation path.
- Strata's source-verified scheduler work-row adapter is integrated on `main` via [PR #117](https://github.com/robertosantosx2/sgf-rs/pull/117). It validates copied plan/completion metadata and preserves slot-version correlation; no native producer, scheduler FFI, KV pointer access, or executor hook is implemented. Source inspection confirms the current Qwen3 inference loop still calls `transformer_forward` token-by-token against its existing contiguous context KV cache, while the new scheduler owns an independent paged arena. These storage/executor paths are not yet connected; a live bridge requires an explicit KV-layout and executor refactor, not merely observer calls.
- No real model, GPU, MSI, TTFT, prefill/decode, memory-transfer, or quality experiment has been run for these integrations.

### Evidence boundary

The current merged work advances offline contracts, codecs, replay and projection semantics. It does not demonstrate physical KV residency control, distributed CoRE, real APP-driven eviction, native cache restoration, numerical attention equivalence, or measurable inference improvement. Each engine remains the sole owner of its allocator, tensors, synchronization and physical reclamation.

Issue [#99](https://github.com/robertosantosx2/sgf-rs/issues/99) was closed after confirming field-level rustdoc on the exported simulator configuration and result fields. Workspace-wide `missing_docs` enforcement remains a separate audit.


## Engine integration checkpoint — 2026-12-16

### LLM.asm

- The fork scheduler was integrated by [llm.asm PR #14](https://github.com/robertosantosx2/llm.asm/pull/14), squash commit `3522596a2c73af16fede0ddc2e085dd97a8d3b07`.
- [llm.asm PR #15](https://github.com/robertosantosx2/llm.asm/pull/15) records the Qwen3 executor integration gap; [PR #16](https://github.com/robertosantosx2/llm.asm/pull/16) specifies the additive page-major K/V layout proposal.
- SGF-RS has a safe 24-byte scheduler work-row adapter and a checked calculator for separate K/V planes with layout `[page][layer][kv_head][token_in_page][head_dim]`.
- The scheduler's existing opaque per-token KV record and the transformer's contiguous K/V cache are not yet connected. The adapter does not infer physical page IDs from logical slots, expose pointers, or call the NASM scheduler.

### Strata

- Current source audit base: `integration/upstream-main-20261216` at `51c71e19b53e8628e2c54809a497d2d75525a7c5`.
- Strata PR #13 was merged into that integration branch as `924b98e873c6383f533fc5836782589eb81c36a7`; its CPU-only ColdStore regressions passed in LEONES run [#49750469925](https://github.com/robertosantosx2/LEONES/actions/runs/49750469925).
- Adaptive DMA PRs #11/#12 remain stacked on the older PR9539 base. LEONES run [#49779077102](https://github.com/robertosantosx2/LEONES/actions/runs/49779077102) is the pinned CUDA 13.0 / SM86 compile-only gate and must finish before those branches can be resolved.
- SGF's Strata observer model copies checkpoint, per-layer KV, pin, unchanged-prefix, pending-copy and stage metadata. It emits only advisory eligibility; Strata retains ownership and performs any release.

### TensorFold

- SGF-RS contains a host-only read-only projection of pool events and authoritative snapshots, including pool/slot generations, COW, snapshots and safe-reuse state.
- TensorFold's upstream observer remains unimplemented. No live Vulkan lifecycle data is exposed through the public C ABI; Stage A still requires maintainer agreement and a TensorFold-owned API.
- Ash has not replied to the coordination comment on [TensorFold #2444](https://github.com/ashhart/TensorFold/issues/2444). No upstream issue or PR has been opened and no TensorFold files have been changed.

### Validation boundary

All SGF adapter code in this checkpoint is host-side and metadata-only. The Strata CPU ColdStore suite and llm.asm PR #17 CI are separate engine tests, not SGF integration tests. The Strata adaptive DMA run is compile-only while in progress; no MSI/GPU execution, KV tensor parity, runtime transport or throughput result is claimed.


### Follow-up adapter slices — 2026-12-16

- [PR #122 — Strata checkpoint observer model](https://github.com/robertosantosx2/sgf-rs/pull/122) merged as `0f682e37c1b6d1beef6c7660e541f656af7993c6`. Full CI passed in [run #49782152538](https://github.com/robertosantosx2/sgf-rs/actions/runs/49782152538): formatting, MSI script syntax, Clippy, workspace tests, rustdoc and release build.
- [PR #123 — llm.asm page-major K/V layout model](https://github.com/robertosantosx2/sgf-rs/pull/123) merged as `349bbeef256c28da2a38e49ceb9b1f763c162db0`. Full CI passed in [run #49782369956](https://github.com/robertosantosx2/sgf-rs/actions/runs/49782369956), including formatting, Clippy, workspace tests, rustdoc and release build.
- The Strata checkpoint model and llm.asm page-major calculator remain metadata/arithmetic-only. They do not expose physical allocations, native pointers, or executor hooks.
- LEONES [PR #433](https://github.com/robertosantosx2/LEONES/pull/433) merged as `d32daf0f7e91c9b4e3a7112ae41ecc357dfb3600`; its pinned Strata CUDA 13.0 / SM86 compile-only run [#49779077102](https://github.com/robertosantosx2/LEONES/actions/runs/49779077102) passed.
- Strata PR #13 merged into `integration/upstream-main-20261216` as `924b98e873c6383f533fc5836782589eb81c36a7`; the CPU-only ColdStore regressions passed in LEONES run [#49750469925](https://github.com/robertosantosx2/LEONES/actions/runs/49750469925).
- Strata adaptive-DMA PRs #11/#12 remain open and draft on the older PR #9675 base. That base is hundreds of commits behind the refreshed integration branch; do not merge them into the refreshed branch without a source-level port/rebase. The successful compile gate is not a GPU parity/runtime result.
- llm.asm PR #17 merged as `46627668c98b9acc14203a707a878f5f1a42fb46`; its exact-head CI [#49779417797](https://github.com/robertosantosx2/llm.asm/actions/runs/49779417797) passed, including the OVMF retry cleanup regression.


## Roadmap checkpoint — 2026-12-18

**Repository main at checkpoint:** `55f621b994d7ce4ef6848a552bdce4934c00505c`.

### Engine integration delta

- SGF-RS PRs [#129](https://github.com/robertosantosx2/sgf-rs/pull/129), [#130](https://github.com/robertosantosx2/sgf-rs/pull/130), [#131](https://github.com/robertosantosx2/sgf-rs/pull/131), [#132](https://github.com/robertosantosx2/sgf-rs/pull/132), [#134](https://github.com/robertosantosx2/sgf-rs/pull/134) and [#135](https://github.com/robertosantosx2/sgf-rs/pull/135) are merged. They synchronize the safe adapter boundary with upstream structured-KV pools, transactions, transformer ops and the opt-in single-slot paged runtime.
- Upstream `robertosantosx2/llm.asm` PR [#28](https://github.com/robertosantosx2/llm.asm/pull/28) is merged. Its CI covers the single-slot `--paged-kv` path, paired pool lifecycle, chat reset, Qwen3-0.6B prefill parity for the tested 20-token page-boundary case, paged decode and QEMU/GRUB smoke. This is not MSI-local validation, multi-slot validation or a performance result.
- `sgf-engine-llm-asm` remains a pointer-free 24-byte work-row mirror plus safe metadata conversion. The 68-byte observer codec, replay and bounded non-blocking queue are offline components. No native SGF producer, runtime transport, FFI, or `sb_plan`/`sb_complete` executor integration is installed.
- Strata integration remains a host-side checkpoint/stage metadata model; there is no native producer or runtime hook.
- TensorFold integration remains a host-side read-only pool projection; no upstream live observer or Vulkan bridge exists.

### Active work and immediate gates

- [PR #136](https://github.com/robertosantosx2/sgf-rs/pull/136) adds test-only guards for stale transfer commit and premature source-pin release in CoRE event replay. Its full GitHub Actions validation is required before merge.
- First native validation gate: run the merged LLM.asm single-slot paged path on the MSI against the contiguous backend, including continuation, reset, cancellation/error recovery and longer context. Do not start multi-slot or parallel workers before this gate.
- Simulator gate: compose the existing CoRE event replay processor with the tiered LRU/APP replay without lossy conversion of 256-bit logical identities. Any surrogate IDs must be replay-local, collision-free mappings, never production cache keys.
- Correctness gate: add deterministic event-order/failure permutations covering transfer abort/commit, source pin lifetime, stale generations, replica replacement and last-copy protection.
- Evidence gate: audit legally redistributable real agent traces and their licenses/privacy constraints before implementing an importer. Synthetic traces and abstract cost units must remain clearly labeled; no TTFT claim follows from them.
- Engine gates after LLM.asm: request/slot lifecycle and native producer; Strata observer-only producer after a stable engine-owned hook; TensorFold only after maintainer agreement on an engine-owned observer API. Engines retain physical allocation, tensor, synchronization and reclamation ownership.

This checkpoint supersedes the older 2026-12-16 integration narrative above where it described the LLM.asm single-slot paged runtime as not yet integrated. It does not upgrade any metadata-only adapter into a live native integration.

## Unified roadmap checkpoint — 2026-12-18 (evening)

**Mainline at checkpoint:** 8733b2bbb80090674d3987d893577222d5795351 (documentation checkpoint; see the current mainline snapshot at the top).

### Work merged since the prior checkpoint

- [PR #136](https://github.com/robertosantosx2/sgf-rs/pull/136) — CoRE transfer ordering regression tests. Merged; full CI passed. Covers stale-generation transfer commit rejection without cursor/metric advancement and source-pin lifetime through destination commit.
- [PR #144](https://github.com/robertosantosx2/sgf-rs/pull/144) — complete public rustdoc for the 68-byte little-endian engine-observer ABI and offline replay API. Merged; formatting, MSI script syntax, Clippy, tests, docs and release build all passed. Issue #128 closed.
- [PR #147](https://github.com/robertosantosx2/sgf-rs/pull/147) — trace-source admissibility and privacy audit. Merged. Selects FreeInference Agentic Trace as the primary metadata-only importer target; no dataset payloads are copied.
- [PR #149](https://github.com/robertosantosx2/sgf-rs/pull/149) — deterministic CoRE + tiered LRU/APP replay composition. Merged; formatting, MSI script syntax, Clippy, all workspace tests, Rust docs and release build passed. It requires explicit request placement and uses replay-local injective surrogates for full-width logical block IDs. Tests cover paired policy replay, placement validation, host/peer promotion, live-resource shutdown rejection and distinct full-width logical identities.
- Issue #138 is completed and closed. Older duplicate/superseded PRs #141, #145 and #148 were closed without merge; their final work was consolidated into #149.

### Current implementation boundary

- CoRE lifecycle replay and the tiered policy simulator now compose on the same ordered prompt stream, but remain host-side deterministic models.
- The composition does not model real tensors, physical transfers, network/directory RPC, concurrent workers, wall-clock serving latency or TTFT.
- FreeInference is the primary real-trace candidate. The dataset declares CC-BY-4.0, includes 16 weeks / 12,002 sessions / 1,186,582 requests, provides block-prefix hashes and timing, and does not publish prompt/message/tool-result text or raw identifiers. Block IDs are week-local and must remain namespaced by week.
- No FreeInference importer has yet been implemented. Issue #139 remains open for immutable revision/license pinning, schema/manifest verification, sanitized streaming import, and deterministic fixture tests. Weka and LMCache remain secondary pending field-level privacy/provenance checks.
- sgf-engine-llm-asm, Strata and TensorFold remain observer/metadata adapters, not live native producers. Issue #140 remains gated on MSI validation of LLM.asm single-slot paged KV path and a stable executor-owned request/slot lifecycle hook.

### Remaining gates, in dependency order

1. **MSI validation of LLM.asm single-slot paged runtime:** compare paged and contiguous inference; multi-turn continuation; reset; cancellation/error recovery; longer context. CI parity for one Qwen3-0.6B page-boundary case is not hardware evidence.
2. **FreeInference importer (#139):** pin immutable dataset commit and license evidence; stream only session/request timing, token counts, mutation metadata and week-scoped block hashes; exclude prompts, messages, tool payloads and account identifiers; add deterministic parser fixtures.
3. **Native LLM.asm producer (#140):** after hardware validation, define executor-owned request/slot lifecycle and emit events only after successful native transitions; bounded non-blocking telemetry, generation fencing and queue-drop accounting.
4. **Strata observer producer:** only after a stable engine-owned hook; no SGF ownership of KV allocation or physical pages.
5. **TensorFold observer producer:** only after maintainer agreement on an engine-owned observer API.
6. **Multi-slot serial interleaving and explicit binding/generation mapping:** only after the single-slot path is hardware-validated.
7. **Parallel workers/concurrency:** separate atomicity and reclamation design after multi-slot serial correctness.

No throughput, TTFT, memory-byte or hardware-performance claim is established by the simulator or the current CI.