# SGF-RS implementation status

**As of:** 2026-12-14  
**Repository:** `robertosantosx2/sgf-rs` · branch `main`  
**Workspace:** repository root

## Delivered

- Six-crate Cargo workspace: core, field, store, recall, bench and CLI.
- Rust 1.96.1 toolchain pin; declared MSRV 1.91.
- No third-party Rust dependencies; `unsafe` forbidden at workspace and crate level.
- Validated session IDs and non-empty half-open token ranges.
- FIFO exact recent window bounded by record count and payload bytes, with checked byte accounting and rejection before mutation on overflow.
- Append-only orbital store with versioned framing, FNV-1a accidental-corruption check, reopen validation, and distinct `CorruptData` versus filesystem `Io` errors.
- Transactional append path: failed writes/syncs attempt truncation and sync back to the original file length; rollback failure preserves both error contexts.
- Regression tests for truncated headers, frame bodies and checksums, and partial append rollback.
- Exact-source ingest and store inspection CLI.
- Fixed-capacity vector semantic field: weighted centroids, mass, representative positions, pooled scalar dispersion, deterministic merge cost, provenance union and stable-softmax attention with log-mass correction.
- Field ingestion preflights total represented mass before a capacity-triggered merge; failed overflow leaves state unchanged.
- 257-observation deterministic replay test checking slot bounds, mass conservation, provenance conservation and identical merge outcomes.
- Deterministic lexical recall ranking and caller-supplied write gate with sensitive-by-default rejection.
- Synthetic full-attention reference and approximation error metrics; payload-only memory accounting.
- Architecture, algorithm, semantic-field, storage-format and benchmark protocol documentation.
- Beautiful Rust mandatory policy, CI enforcement and daily GitHub audit automation.
- Low-impact CPU-only MSI validation script at `scripts/msi_validate.sh`.

## GitHub validation

The following PR checks completed successfully on their respective heads:

- [PR #3 — public API documentation](https://github.com/robertosantosx2/sgf-rs/pull/3), CI run [#49269401239](https://github.com/robertosantosx2/sgf-rs/actions/runs/49269401239).
- [PR #4 — failure-atomic bounded field updates](https://github.com/robertosantosx2/sgf-rs/pull/4), CI run [#49271404309](https://github.com/robertosantosx2/sgf-rs/actions/runs/49271404309).
- [PR #5 — storage corruption/I/O error boundaries](https://github.com/robertosantosx2/sgf-rs/pull/5), CI run [#49271443697](https://github.com/robertosantosx2/sgf-rs/actions/runs/49271443697).
- [PR #6 — rollback of partial appends](https://github.com/robertosantosx2/sgf-rs/pull/6), CI run [#49271703734](https://github.com/robertosantosx2/sgf-rs/actions/runs/49271703734).
- [PR #7 — long-run field conservation/replay](https://github.com/robertosantosx2/sgf-rs/pull/7), CI run [#49271737673](https://github.com/robertosantosx2/sgf-rs/actions/runs/49271737673).

Each listed run passed formatting check, MSI script syntax validation, Clippy with warnings denied, workspace tests, rustdoc and release build.

A separate local MSI CPU-only validation passed at commit `92995f67a83de52c38508143a008990910837761`. That is historical baseline evidence, not a fresh hardware validation of the later PRs. The later changes were validated through GitHub Actions; no model or GPU workload was run.

## Not yet demonstrated

Model K/V adapter, RoPE integration, real-model attention equivalence, hardware profiling, model-quality experiment and TensorFold integration have **NOT BEEN RUN**. The vector semantic field is not an attention implementation for a real model.

## Known limitations

- FNV-1a detects accidental corruption; it is not cryptographic authentication.
- The store has no encryption, deletion, compaction, index, multi-process writer protocol or crash-tail recovery after sudden process/power loss. The append rollback covers reported write/sync errors when rollback itself succeeds.
- Semantic merge is O(slot_count²), uses explicit heuristic weights, and stores scalar dispersion rather than full covariance.
- Representative positions are weighted means; there is no RoPE frame mapping.
- Lexical recall is a deterministic baseline and may count substring matches; it is not semantic retrieval.
- No K/V extraction, exact causal KV restoration, GPU kernel or model adapter exists.

## Gate to hardware/model work

The current core-only changes have passed the full GitHub CI pipeline. Hardware/model integration remains a separate gate and must be justified by a concrete adapter or performance question; routine correctness changes should continue to use GitHub CI first.
