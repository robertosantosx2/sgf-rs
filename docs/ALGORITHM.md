# Algorithm roadmap

This document separates implemented behavior from hypotheses.

## Implemented reference behavior

- Exact source record and provenance types.
- Bounded FIFO exact recent window with checked byte accounting.
- Append-only durable store with framing, accidental-corruption checksum, distinct truncation/I/O errors, and rollback after reported append write/sync failures.
- Deterministic lexical recall baseline.
- Fixed-capacity vector semantic field with weighted key/value centroids.
- Mass-weighted representative positions and pooled scalar key/value dispersion.
- Deterministic minimum-cost pairwise merge with configurable key, value, dispersion and relative-position weights.
- Source provenance union on every merge.
- Stable-softmax attention over wells with a log-mass correction.
- Exact-source ingest and store inspection CLI.
- Regression coverage for failed-ingest atomicity, storage truncation, partial append rollback, long replay determinism, capacity, mass and provenance conservation.

The vector semantic field is an independent mathematical prototype. Its merge-cost formula and default weights are engineering hypotheses, not a claim about the paper's undisclosed implementation. The approximation is exact only for the special identical-key case within each well.

## Not implemented

- Model-specific K/V extraction or runtime adapter.
- RoPE transformation, bounded positional frame or causal-mask integration.
- Per-layer/per-head fields, GQA/MQA layout, hybrid attention or quantized KV handling.
- Surprisal/write gates and production semantic recall ranking.
- Exact causal KV capture/restoration or KV rehydration.
- GPU kernels, SIMD optimization or TensorFold integration.

## Required experiments

1. Compare approximate attention against uncompressed token attention on controlled synthetic vectors.
2. Sweep slot budgets and merge weights; report output/attention error distributions.
3. Test recency, ordering, duplicate and ambiguity workloads.
4. Add numerical-boundary and adversarial-input tests for merge cost and attention.
5. Connect one model adapter only after vector-level results are reproducible.
