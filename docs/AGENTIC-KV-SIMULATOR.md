# Agentic KV simulator usage and evidence boundary

**Status:** deterministic research simulators; not a serving runtime or TTFT benchmark.

## Components

- `sgf-cache`: exact-KV identity, in-process directory, replica pins, duplicate-HBM reclamation and source-pinned transfer commit.
- `sgf-recall::app`: rewrite-aware APP state and victim arbitration.
- `sgf-bench::simulator`: unit-capacity per-instance LRU versus coordinated logical residency.
- `sgf-bench::tiered`: local HBM, peer HBM and host residency with abstract costs; `access_agentic` uses APP for local and host victim selection while `access` preserves an LRU baseline.
- `sgf-bench::traces`: deterministic synthetic agentic traces, single-pool LRU/coordinated replay, and paired three-tier LRU/APP replay.

APP and the three-tier cache are composed in a paired synthetic replay path. A second composition, `sgf_bench::core_tiered_replay`, replays one ordered CoRE event stream and explicit prompt-placement records through CoRE lifecycle validation and paired LRU/APP tier simulations. This remains a deterministic host-side model: no shared physical directory, physical transfer, concurrency or distributed control plane is integrated into the tiered policy replay.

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

The `sgf_bench::tiered` API exposes `TieredCache`, `TieredConfig`, `TieredMetrics` and `CacheTier`. Configure local and host block capacities and caller-defined peer/host/recompute costs. Both paths perform prefix-closed lookup, promote peer and host hits to local HBM, drop a host source only after local promotion succeeds, and reclaim an evicted HBM duplicate without host demotion when another peer HBM copy remains. `access` retains LRU victim selection; `access_agentic` observes session rewrites and uses APP to arbitrate obsolete, private-tail and shared-LRU candidates for local and host eviction.

The costs are abstract integer units, not milliseconds, microseconds, TTFT estimates or measured bandwidth. Capacities count unit blocks; no bytes-per-block or allocator overhead is represented.

## Paired multi-tier trace replay

`sgf_bench::traces::compare_lru_and_app_tiered` replays the same generated request sequence through two fresh `TieredCache` instances with identical capacities and cost units. The LRU side calls `access`; the APP side calls `access_agentic` with the trace's session, global request sequence and accumulated think-time clock. It returns per-policy tier counters and final local/host occupancy. This is a deterministic policy comparison, not a latency measurement. The synthetic output-token count is trace metadata and is not used to model decode time.

## Compare APP and LRU on the same three-tier trace

`compare_lru_and_app_tiered` runs the same synthetic events through independent LRU and APP caches:

```rust
use sgf_bench::tiered::TieredConfig;
use sgf_bench::traces::{
    compare_lru_and_app_tiered, generate_agentic_trace, SyntheticTraceConfig,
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
let result = compare_lru_and_app_tiered(
    &trace,
    TieredConfig {
        local_capacity_blocks: 8,
        host_capacity_blocks: 32,
        peer_cost: 3,
        host_cost: 8,
        recompute_cost: 20,
    },
);
assert_eq!(result.lru.requests, result.app.requests);
```

The function returns per-tier counters and final local/host occupancy for both policies. It accumulates the trace's think-time values into the monotonic clock used by APP. Output-token lengths are retained as workload metadata only; they do not simulate decode latency. For event-level CoRE composition, `core_tiered_replay::replay_core_with_tiered` requires explicit placement metadata for each `PromptObserved` key (session ID + request sequence), since the CoRE event schema intentionally does not carry the serving instance or wall-clock time. It assigns deterministic, injective `u64` surrogates to the full 256-bit `LogicalBlockId` values only within one replay call; these surrogates are not durable or production cache identities.

## APP victim arbitration

`AdaptivePrefixPortfolio::observe_request` updates session prompt and return statistics. Callers must invoke `mark_shared` when an identity becomes shared, provide the current private-tail candidates and shared-group LRU candidate to `select_victim`, and enforce active pins before physical eviction. The policy returns a ranking decision only. It does not manage a cache, run full capacity-normalized shadow allocations or perform admission reservation.

## CoRE transfer contract

`ResidencyDirectory` is an in-memory deterministic model. Pin exact replica generations before reads/transfers. `TransferTxn::commit_to_directory` requires a registered pinned source and matching destination generation; it publishes the destination before the caller may unpin and reclaim the source with `remove_generation`. That transfer/reclamation path rejects pinned replicas and removal of the final copy. A separate `evict_unpinned_replica` operation permits an explicit policy-driven eviction of the final copy only after it is unpinned, and removes the empty directory entry. This is not a concurrent or distributed protocol: production code still needs atomic leases/fencing, destination reservation, transfer verification, durable metadata, restart reconciliation and safe failure fallback.

## What these simulators do not prove

- No real Codex, OpenHands, SWE-agent or CATraces trace has been imported or replayed.
- APP is integrated with the tiered simulator for synthetic policy replay. The `core_tiered_replay` composition now validates CoRE event ordering and drives paired LRU/APP simulations from the same prompt placements. It remains host-side synthetic replay only.
- No actual KV tensors, model adapters, RoPE, GQA/MQA layout or GPU operations are present.
- No transfer overlap, network topology, directory RPC, concurrency, bytes-per-block or measured serving latency is modeled.
- No TTFT, throughput, memory-byte or model-quality claim can be derived from these block counters or abstract costs.
- Paper-reported results remain external and unreproduced.

Next research gate: compose the CoRE event replay processor with the tiered event engine, add cross-model event-order and transfer-failure property tests, then evaluate legally redistributable real traces before considering runtime integration.
