# Phase 2 joint simulator completion workstream

## Scope
This document defines the Phase 2 simulator implementation and evidence contract. It does not claim that every policy or dimension is already simulated.

## Existing foundation
SGF-RS already contains deterministic prefix-residency replay, synthetic agentic traces, LRU/APP tiered replay and CoRE lifecycle projection. Existing metrics are abstract block counts/cost units; they are not physical bytes, milliseconds, bandwidth, or GPU measurements.

## Required extensions
1. Model sessions, requests, prompt blocks, KV block sizes, RAM/VRAM budgets, host storage and explicit allocator/metadata overhead.
2. Implement the versioned event schema defined in [the deterministic replay event contract](PHASE2-DETERMINISTIC-REPLAY-EVENT-CONTRACT-2026-12-23.md), then add deterministic replay with stable ordering, event IDs, seed/config manifests and replay hashes.
3. Compare independent LRU, LFU, sliding-window, SGF, exact-KV-compatible residency, and tiered/peer/host variants under identical traces and budgets.
4. Keep CoRE residency coordination and APP victim selection as separate ablation dimensions.
5. Add KVarN compression/representation and QSA scheduling dimensions independently; define interfaces and parameter matrices rather than conflating them into one score.
6. Add factorial ablations, multi-seed confidence intervals, sensitivity sweeps and workload strata (reuse, rewrites, concurrency, prompt length, output length, transfer availability).
7. Emit raw event traces, per-policy event outcomes, aggregate metrics, config, environment and SHA-256 manifest.

## Required simulator outputs
- Prefix-hit/recompute blocks and exact-KV hit/miss parity.
- Peak and time-weighted RAM/VRAM/host occupancy in bytes, including overhead assumptions.
- Evictions, promotions, transfers, failed transfers, pinned-block pressure and fragmentation assumptions.
- Abstract modeled cost kept distinct from measured wall-clock latency.
- Deterministic replay digest and complete provenance.

## Safety/correctness invariants
- Never reclaim the last valid exact-KV copy.
- Pinned or in-flight blocks cannot be evicted.
- Prefix reachability remains closed; no suffix is reported as a hit across a missing prefix block.
- Transfer destination becomes visible only after commit; source retirement follows confirmed eviction.
- Policy comparisons use identical traces, initial state, capacities and event ordering.

## Acceptance gates
- Unit/property tests for event ordering, replay determinism, capacity conservation, pinning, transfer commit/abort and exact-KV identity.
- Multi-seed paired comparisons and predeclared statistical reporting.
- CI reproducibility test that regenerates and verifies trace/result hashes.
- No physical memory, latency or throughput claim without a corresponding runtime measurement.

## Validation
Documentation-only workstream contract. Implementation must be split into independently testable PRs and merged only after Rust format, Clippy, workspace tests and artifact reproducibility checks pass.
