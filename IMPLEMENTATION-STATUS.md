# SGF-RS implementation status

**As of:** 2026-12-14  
**Repository:** `robertosantosx2/sgf-rs` · branch `main`  
**Workspace:** repository root

## Delivered

- Seven-crate Cargo workspace: core, field, store, recall, cache, bench and CLI.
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
- Initial rewrite-aware Adaptive Prefix Portfolio (APP) policy in `sgf-recall`: LCP rewrite detection, obsolete private suffix tracking, eight relative-position retention estimates, per-session/global request and wall-clock return moments, E0/E1/E2 shadow reward selection, and private-tail scoring.
- Initial exact-KV residency primitives in `sgf-cache`: opaque cryptographic namespace/prefix digests, logical block identities, multi-replica directory entries, duplicate-HBM-first reclamation, generation-fenced transfer transactions, and prefix-closed reachability.
- Deterministic multi-instance prefix-cache simulator in `sgf-bench`: independent per-instance LRU versus a coordinated global logical-residency pool; reports prefix-hit blocks, recomputed blocks, full-prefix hits and evictions.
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

## Multi-instance agentic KV research in progress

The CoRE/APP research integration is documented in [research/CORE-APP-REVIEW.md](research/CORE-APP-REVIEW.md), [docs/MULTI-INSTANCE-KV-RESIDENCY.md](docs/MULTI-INSTANCE-KV-RESIDENCY.md), [docs/ADAPTIVE-PREFIX-PORTFOLIO.md](docs/ADAPTIVE-PREFIX-PORTFOLIO.md), and [docs/AGENTIC-KV-TRACE-BENCHMARK.md](docs/AGENTIC-KV-TRACE-BENCHMARK.md). These are specifications and evaluation plans only; no CoRE directory, APP eviction algorithm, trace simulator, multi-instance runtime connector or vLLM/Mooncake integration has been implemented. Paper results remain external and unreproduced.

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
- CoRE directory consistency is only modeled in-process; no distributed leases, fencing service, sharded owner protocol, durable metadata or restart reconciliation exists.
- `sgf-cache` accepts caller-provided digest values; it does not canonicalize compatibility manifests or compute cryptographic prefix hashes.
- APP is an initial policy component: serving-layer block ownership, private/shared transitions, full shadow allocation, candidate arbitration with shared LRU, active-pin exclusion and actual eviction are not implemented.
- The trace simulator uses abstract block identities and capacities; it omits host/peer transfer costs, network topology, directory overhead, concurrent/in-flight transfers, trace ingestion and measured latency.

## Gate to hardware/model work

The current core-only changes have passed the full GitHub CI pipeline on their PR heads. Hardware/model integration remains a separate gate and must be justified by a concrete adapter or performance question; routine correctness changes should continue to use GitHub CI first.
