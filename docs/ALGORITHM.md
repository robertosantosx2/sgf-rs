# Algorithm roadmap

This document separates implemented behavior from hypotheses.

## Implemented reference behavior

- Exact source record and provenance types.
- Bounded FIFO exact recent window with checked byte accounting.
- Append-only durable store with framing, accidental-corruption checksum, distinct truncation/I/O errors, oversized-frame rejection before allocation, and rollback after reported append write/sync failures.
- Deterministic lexical recall baseline that counts distinct case-insensitive query terms once per query.
- Caller-supplied write gate with sensitive-by-default rejection and finite score saturation.
- Fixed-capacity vector semantic field with weighted key/value centroids.
- Mass-weighted representative positions and pooled scalar key/value dispersion.
- Deterministic minimum-cost pairwise merge with configurable key, value, dispersion and relative-position weights; unrepresentable finite-weight cost saturates at `f64::MAX`.
- Source provenance union on every merge.
- Stable-softmax attention over wells with a log-mass correction.
- Synthetic exact full-attention reference and reusable fixed-capacity field evaluator reporting max absolute error and MSE.
- Exact-source ingest and store inspection CLI.
- Regression coverage for failed-ingest atomicity, storage truncation/malformed frames, partial append rollback, long replay determinism, capacity, mass and provenance conservation, and numeric boundaries.

The vector semantic field is an independent mathematical prototype. Its merge-cost formula and default weights are engineering hypotheses, not a claim about the paper's undisclosed implementation. The approximation is exact only for the special identical-key case within each well.

## Not implemented

- Model-specific K/V extraction or runtime adapter.
- RoPE transformation, bounded positional frame or causal-mask integration.
- Per-layer/per-head fields, GQA/MQA layout, hybrid attention or quantized KV handling.
- Production surprisal extraction, privacy classification or semantic recall ranking.
- Exact causal KV capture/restoration or KV rehydration.
- GPU kernels, SIMD optimization or TensorFold integration.

## Required experiments

1. Run the new evaluator over a reproducible matrix of slot budgets, key/value dimensions, dispersion patterns and merge weights.
2. Report max absolute error, MSE, output error distributions and worst cases for each configuration.
3. Test recency, ordering, duplicate and ambiguity workloads; determine whether the current position penalty is sufficient.
4. Add randomized/property-based numerical tests only with deterministic seeds and reproducible artifacts.
5. Connect one model adapter only after vector-level results are reproducible and an explicit error budget is agreed.
