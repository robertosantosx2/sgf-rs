# Agentic KV cache trace benchmark plan

**Status:** benchmark protocol plus partial deterministic simulator components. No real-trace importer or serving benchmark is implemented.

## Research question

Under identical aggregate GPU/host capacity, which residency and eviction policy maximizes reachable contiguous-prefix reuse and minimizes TTFT for multi-instance agentic coding traffic? Separate policy quality from connector/runtime overhead.

## Workloads and trace schema

Prefer legally redistributable real traces. Candidate sources from the paper include Codex/SWE-bench Pro, OpenHands/SWE-rebench, SWE-agent and CATraces. Verify each dataset's license, privacy constraints, availability and whether prompt text or only token/cache-read counts are exposed before use. Do not reconstruct or publish private prompt contents. If only cache-read counts exist, label synthetic reconstruction clearly and never present it as original prompt text.

Canonical event fields:

- global request sequence and monotonic arrival/completion times;
- tenant namespace, session ID and branch/lineage ID;
- instance selected by scheduler;
- compatibility namespace/model fingerprint;
- ordered full-block prefix digests (or token IDs in a protected local fixture);
- previous prompt length, new prompt length and computed LCP;
- input/output token counts, think time, tool-turn/rewrite annotations where available;
- cache source by block (local, peer, host, miss), transfer and prefill timings when serving data exists.

Keep raw trace identifiers pseudonymized. Avoid storing secrets, source code, user prompts or API credentials in Git.

## Baselines and ablations

Run cold-cache and warm-cache phases with equal aggregate capacity and identical request-to-instance assignment for:

1. per-instance LRU + host write-through baseline;
2. prefix-aware tail LRU;
3. session-affinity routing alone;
4. global directory/peer reads only (CoRE-G);
5. eviction-triggered demotion only (CoRE-L);
6. drop-after-load only (CoRE-D);
7. complete CoRE (G+L+D);
8. APP-E0, APP-E1, APP-E2 frozen policies;
9. adaptive APP portfolio;
10. CoRE+APP and CoRE+affinity combinations.

Do not combine CoRE mechanisms in a way that removes the only globally reachable copy. Preserve the paper's warning that demotion/drop without global sharing can reduce hits.

## Simulator stages

**Stage 1 — abstract deterministic model (implemented):** `sgf-bench::simulator` replays opaque block IDs with unit capacity and compares independent per-instance LRU with a coordinated global logical-residency pool. It enforces prefix-closed hits and reports abstract block counts.

**Stage 2 — tiered capacity/transfer model (partial):** `sgf-bench::tiered` models local HBM, peer HBM and shared host blocks, local/host LRU, peer/host promotion, host drop after successful local promotion, duplicate-HBM-first reclamation and caller-supplied abstract cost units. It does not derive bytes per block from a model manifest and does not model network topology, directory RPC, overlap, concurrency or measured latency.

**Stage 3 — trace replay (partial):** `sgf-bench::traces` generates deterministic synthetic interleaved sessions with shared prefixes, private suffix growth, periodic rewrites, short output lengths and think-time metadata. Paired replay compares single-pool policies and three-tier LRU/APP. `sgf-bench::core_tiered_replay` additionally composes ordered CoRE lifecycle validation with paired LRU/APP tier replay using explicit prompt-placement metadata and replay-local injective logical-ID surrogates. There is still no approved real-trace importer.

**Stage 4 — target-runtime integration (not implemented):** only after simulator correctness and trace evaluation, add observer-first adapters for the three selected runtimes: TensorFold, Strata and LLM.asm. Each adapter must use that engine's native cache identity, allocator, pinning and transfer lifecycle; SGF must not own or reinterpret native KV tensors. Validate one engine at a time with engine-side CI and differential restore tests before measuring TTFT, transfer, prefill and cache accounting. vLLM and Mooncake are explicitly out of scope.

See [Agentic KV simulator usage](AGENTIC-KV-SIMULATOR.md) for exact APIs and reproducible test commands.

## Metrics

- mean, median, p95 and p99 TTFT; prefill tokens/s;
- contiguous-prefix token/block hit rate, not arbitrary block hit rate;
- local/peer/host/miss fractions and per-request reachable frontier;
- unique logical bytes, physical bytes, duplicate bytes, pinned bytes, in-flight bytes and tier occupancy;
- directory lookups/latency, peer transfer count/bytes/latency, host transfer count/bytes/latency, demotion write volume;
- eviction count/reason, obsolete suffix reclamation, APP model selection and predictor regret/feedback;
- CPU time and metadata memory per request/session;
- failure/retry/fallback counts and cache correctness violations (must be zero).

Report warm-up policy, cold-start behavior, sample counts, trace hashes, dataset/license, commit SHA, model/runtime manifest, capacity units, concurrency, topology, hardware, timing source and full command line. Use paired trace replay and multiple deterministic seeds where randomness is required. Publish raw machine-readable summaries.

## Statistical and correctness requirements

- Paired comparisons on the same trace and request placement; confidence intervals for TTFT and hit-rate deltas.
- Separate workloads near cache-reuse saturation; overhead can outweigh gains there.
- Report each workload independently; do not report only the best case or aggregate away regressions.
- Validate prefix frontier against a slow reference implementation.
- Property tests for directory operations, duplicate reclamation, no-last-copy-loss, transfer failure, LCP rewrites and active pin safety.
- Run event-order permutations for concurrent insert/read/evict/transfer-complete races.
- Distinguish simulator-estimated TTFT from measured serving TTFT. Never convert hit-rate improvement directly into a claimed TTFT percentage.

## Promotion gates

No policy is promoted as default until it beats LRU/prefix-tail baselines on a predeclared representative workload set without correctness regressions, reports tail latency and overhead, and shows benefits at the target instance count and memory topology. CoRE and APP must each be ablated independently before evaluating their combination.
