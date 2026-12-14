# Agentic KV simulator usage and evidence boundary

**Status:** deterministic research simulators; not a serving runtime or TTFT benchmark.

## Components

- `sgf-cache`: exact-KV identity, in-process directory, replica pins, duplicate-HBM reclamation and source-pinned transfer commit.
- `sgf-recall::app`: rewrite-aware APP state and victim arbitration.
- `sgf-bench::simulator`: unit-capacity per-instance LRU versus coordinated logical residency.
- `sgf-bench::tiered`: local HBM, peer HBM and host residency with abstract costs.
- `sgf-bench::traces`: deterministic synthetic agentic traces and paired single-pool replay.

These components are not yet composed into one event engine. In particular, the tiered simulator does not call the APP policy or the CoRE directory, and the synthetic paired replay currently compares only the single-pool LRU and coordinated policies.

## Run the deterministic checks

From the repository root:

```sh
cargo test -p sgf-cache --locked
cargo test -p sgf-recall --locked
cargo test -p sgf-bench --locked
cargo clippy --workspace --all-targets -- -D warnings
```

The same commands are covered by the repository's full GitHub Actions workflow. No local MSI validation is required for these pure-Rust policy/simulator changes.

## Generate and compare a synthetic trace

The API is exposed by `sgf_bench::traces`:

```rust
use sgf_bench::traces::{
    compare_lru_and_coordinated, generate_agentic_trace, SyntheticTraceConfig,
};

let trace = generate_agentic_trace(
    42,
    SyntheticTraceConfig {
        sessions: 4,
        requests_per_session: 12,
        shared_prefix_blocks: 3,
        max_private_suffix_blocks: 8,
        instances: 2,
        rewrite_every: 3,
    },
);
let paired = compare_lru_and_coordinated(&trace, 32, 2);
assert_eq!(paired.per_instance_lru.requests, paired.coordinated.requests);
```

The generator preserves leading shared blocks, grows session-private suffixes between rewrites, periodically truncates/rebranches suffixes, and records short output and think-time metadata. Block identities are monotonically allocated synthetic fixture IDs; they are not cryptographic prefix digests and must never be used as production cache keys.

## Simulate local, peer and host tiers

The `sgf_bench::tiered` API exposes `TieredCache`, `TieredConfig`, `TieredMetrics` and `CacheTier`. Configure local and host block capacities and caller-defined peer/host/recompute costs. The model performs prefix-closed lookup, promotes peer and host hits to local HBM, drops a host source only after local promotion succeeds, demotes local LRU victims to host, and reclaims an evicted HBM duplicate without host demotion when another peer HBM copy remains.

The costs are abstract integer units, not milliseconds, microseconds, TTFT estimates or measured bandwidth. Capacities count unit blocks; no bytes-per-block or allocator overhead is represented.

## APP victim arbitration

`AdaptivePrefixPortfolio::observe_request` updates session prompt and return statistics. Callers must invoke `mark_shared` when an identity becomes shared, provide the current private-tail candidates and shared-group LRU candidate to `select_victim`, and enforce active pins before physical eviction. The policy returns a ranking decision only. It does not manage a cache, run full capacity-normalized shadow allocations or perform admission reservation.

## CoRE transfer contract

`ResidencyDirectory` is an in-memory deterministic model. Pin exact replica generations before reads/transfers. `TransferTxn::commit_to_directory` requires a registered pinned source and matching destination generation; it publishes the destination before the caller may unpin and reclaim the source. Last-copy and pinned-copy removal are rejected. This is not a concurrent or distributed protocol: production code still needs atomic leases/fencing, destination reservation, transfer verification, durable metadata, restart reconciliation and safe failure fallback.

## What these simulators do not prove

- No real Codex, OpenHands, SWE-agent or CATraces trace has been imported or replayed.
- APP, CoRE directory and tiered simulator are not yet integrated in one replay engine.
- No actual KV tensors, model adapters, RoPE, GQA/MQA layout or GPU operations are present.
- No transfer overlap, network topology, directory RPC, concurrency, bytes-per-block or measured serving latency is modeled.
- No TTFT, throughput, memory-byte or model-quality claim can be derived from these block counters or abstract costs.
- Paper-reported results remain external and unreproduced.

Next research gate: compose the APP policy and CoRE directory into the tiered event simulator, add invariant/property tests for event-order permutations, then evaluate legally redistributable real traces before considering runtime integration.
