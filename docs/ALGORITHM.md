# Algorithm roadmap

This document separates implemented behavior, research hypotheses, and native-runtime work that remains unimplemented. It is an implementation map, not a claim that SGF-RS reproduces the full reference paper.

## Research foundations

The primary semantic-memory reference is Curtis Siemens, [Fixed Memory, Long Context: Semantic Gravity Fields for Unmodified Language Models](https://arxiv.org/abs/2612.17084). The related exact-KV residency reference is Ling et al., [Coordinated KV Cache Residency and Adaptive Prefix Eviction for Agentic LLM Serving](https://arxiv.org/abs/2612.16206).

Read [Research foundations and attribution](RESEARCH-FOUNDATIONS-AND-ATTRIBUTION.md), the [LEONES KV research portfolio](KV-RESEARCH-PORTFOLIO.md), and [Semantic versus exact-KV boundaries](SEMANTIC-AND-EXACT-KV-BOUNDARIES.md) before extending the model or an engine adapter.

## Implemented reference behavior

- Exact source record and provenance types.
- Bounded FIFO exact recent window with checked byte accounting.
- Append-only durable store with framing, accidental-corruption checksum, distinct truncation/I/O errors, oversized-frame rejection before allocation, and rollback after reported append write/sync failures.
- Deterministic lexical recall baseline that counts distinct case-insensitive query terms once per query.
- Caller-supplied write gate with sensitive-by-default rejection and finite score saturation.
- Fixed-capacity vector semantic field with weighted key/value centroids.
- Mass-weighted representative positions and pooled scalar key/value dispersion.
- Deterministic minimum-cost pairwise merge with configurable key, value, dispersion and relative-position weights; unrepresentable finite-weight cost saturates at f64::MAX.
- Source provenance union on every merge.
- Stable-softmax attention over wells with a log-mass correction.
- Synthetic exact full-attention reference and reusable fixed-capacity field evaluator reporting max absolute error and MSE.
- Exact-source ingest and store inspection CLI.
- Initial rewrite-aware APP candidate ranking and return-time portfolio logic.
- Exact-KV compatibility manifest and chained-prefix identity interfaces.
- In-process logical-block replica directory, pin accounting and transfer-commit primitives.
- Deterministic single-pool and tiered residency simulators, synthetic trace replay, and CoRE/APP replay composition.
- Safe, versioned engine-observer telemetry codec, deterministic offline replay and bounded non-blocking queue.
- Host-side TensorFold pool projection, llm.asm scheduler work-row mapping and checked page-major K/V layout arithmetic, and Strata checkpoint/stage observation models.

The vector semantic field is an independent mathematical prototype. Its merge-cost formula and default weights are engineering hypotheses, not a claim about the paper's undisclosed implementation. The approximation is exact only for the special identical-key case within each well.

## Not implemented

- Model-specific K/V extraction from a live inference runtime.
- RoPE transformation, bounded positional frame or causal-mask integration.
- Per-layer/per-head production fields, GQA/MQA layout, hybrid attention or quantized KV runtime handling.
- Production surprisal extraction, privacy classification or semantic recall ranking.
- Exact causal KV capture/restoration or native KV rehydration.
- GPU kernels, SIMD optimization or model-level long-context quality benchmarks.
- Live native producers, FFI, process transport, allocator hooks or physical eviction control.
- Distributed CoRE directory/leases and measured serving TTFT.

A host-side adapter or simulator is not a live runtime integration. The native engine remains the authority for tensor identity, allocation, page tables, pins, synchronization, transfer completion and reclamation.

## Research boundaries

### Semantic field

A well stores an approximate representation of historical K/V observations. The log-mass correction is exact only when all keys represented by a well are identical. For heterogeneous keys, the centroid changes the attention distribution. Measure max absolute error, MSE, output distribution and worst cases; do not infer quality from memory reduction.

### Orbital storage and recall

The current store preserves exact source payload bytes with versioned framing and accidental-corruption detection. It is not a KV tensor snapshot format. The current recall scorer is lexical and the write gate receives caller-provided signals; neither is a production semantic retriever or privacy classifier.

### CoRE / APP

CoRE/APP operates on exact logical KV blocks and their reachability/residency. APP ranks inactive candidates after prefix rewrites; it does not free buffers. CoRE models logical identity and physical replicas; its in-process directory is not a distributed consistency service. See [CORE-APP-REVIEW.md](../research/CORE-APP-REVIEW.md).

### KVarN and QSA

KVarN is a KV representation/codec research line. QSA is an attention selection/read-traffic line. Neither is implemented as an SGF-RS codec or model runtime. The LEONES KVarN proposal targets Strata QSA geometry and must retain accepted-prefix, staging, generation-commit and page-publication invariants. See [KV-RESEARCH-PORTFOLIO.md](KV-RESEARCH-PORTFOLIO.md).

## Required experiments

1. Run the evaluator over a reproducible matrix of slot budgets, key/value dimensions, dispersion patterns and merge weights.
2. Report max absolute error, MSE, output error distributions and worst cases for each configuration.
3. Test recency, ordering, duplicate and ambiguity workloads; determine whether the current position penalty is sufficient.
4. Add randomized/property-based numerical tests only with deterministic seeds and reproducible artifacts.
5. Test APP and CoRE independently before evaluating their combination.
6. Keep exact-KV identity, prefix reachability, pinning, generation fencing and transfer failure tests separate from semantic-field numerical tests.
7. Connect one model adapter only after vector-level results are reproducible and an explicit error budget is agreed.
8. Require engine-owned native lifecycle hooks and model-level differential restore tests before enabling runtime behavior.
