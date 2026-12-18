# FreeInference metadata importer plan — 2026-12-18

## Decision and pinned source evidence

The first corpus remains **FreeInference Agentic Trace**:

- Dataset: https://huggingface.co/datasets/harvardMadsys/freeinference_agentic_trace
- Dataset card license declaration: CC-BY-4.0.
- Reproduction repository: https://github.com/HarvardMadSys/freeinference_agentic_trace
- Reproduction-code revision inspected: `58e7fc5934b446b33b8eb9c5c28977eace4dc154`.
- The Hugging Face dataset tree currently displays release commit `2ae3d35`; this is only an abbreviated UI identifier, **not** an adequate immutable revision pin. The full dataset commit SHA and exact dataset-card/license bytes still have to be resolved before a production import is accepted.

The dataset card describes 16 weeks, 12,002 sessions, 1,186,582 requests and 1,213,347 tool calls. It explicitly states that prompt/message text, tool results and raw identifiers are not released. The dataset is published as week-scoped traces and derived Parquet tables.

## Source layout and schema verified

At the inspected reproduction-code revision, the source schema defines:

- `release/<week>/traces/<day>.jsonl` in the reproduction repository; the current Hugging Face card describes the distributed primary traces as compressed `.jsonl.zst`.
- Processed per-week `sessions.parquet`, `requests.parquet` and `tool_calls.parquet` tables.
- Request columns include `session_id`, `step`, `start_ms`, `end_ms`, `ttft_ms`, prompt/completion/cache-read token counts, mutation transition/cause, and `block_ids`.
- `block_ids` are 64-bit integers scoped to a release week. Each block represents 16 tokens using `o200k_base`; block IDs must always be keyed by `(week, block_id)`.
- Session IDs are pseudonymous grouping keys. Account/user IDs, tool arguments, tool results and all message text are excluded from SGF output.

The reproduction source's schema is pinned at:
https://github.com/HarvardMadSys/freeinference_agentic_trace/blob/58e7fc5934b446b33b8eb9c5c28977eace4dc154/release/schema.py

The source repository's README and schema are implementation references, not a substitute for pinning the dataset repository revision and its license evidence.

## Importer design constraints

1. **Do not download the full 108-GB-decompressed raw corpus for routine development.** Use a single explicitly selected week and the processed Parquet request table where possible.
2. Stream Parquet row groups/batches and read only the required request columns. Do not materialize the full block-ID column for all weeks in memory.
3. Validate each selected week's manifest and the recorded hashes before consuming any rows.
4. Drop `user_id`, session IDs, model/provider names, tool names, tool arguments, tool results, prompts and message payloads. Assign deterministic importer-local session ordinals instead of exporting source identifiers.
5. Namespace every block with the exact week string. Never cast a workload block identity into `LogicalBlockId` or an engine-native KV handle.
6. Preserve request timestamps and within-session step order. The processed request table is sorted by session/step, not by global arrival time. A global multi-session replay therefore needs a bounded external-sort/merge stage by `start_ms`; it must not pretend file or row-group order is arrival order.
7. The source does not provide serving-instance placement or authoritative CoRE lifecycle events. Do not infer either. The first importer may drive a clearly labelled single-instance workload replay; it cannot claim a real multi-instance placement, CoRE event replay, KV transfer, cache-hit rate or TTFT result.
8. Keep the importer optional and outside the Rust dependency graph. The workspace's zero-third-party-dependency and `unsafe_code = forbid` constraints remain unchanged. The importer must have a small sanitized fixture suite and must never commit source dataset rows.

## Minimal normalized output

Use a versioned, content-minimized workload schema containing only:

- release week;
- deterministic local session ordinal and request ordinal;
- within-session request step;
- request start/end/TTFT milliseconds;
- prompt, completion and cache-read token counts;
- allowlisted mutation transition;
- week-scoped block IDs.

The output must include provenance metadata: full dataset commit SHA, dataset-card/license evidence hash, inspected reproduction-code SHA, selected week manifest SHA-256, importer version and normalized output SHA-256. Missing required provenance is a hard failure, not a warning.

## Acceptance gates for issue #139

- [ ] Resolve and pin the full Hugging Face dataset commit SHA (the abbreviated `2ae3d35` is insufficient).
- [ ] Preserve the exact dataset-card/license text or a verified SHA-256 of it.
- [ ] Pin the selected week(s) and validate each manifest plus every selected source file hash.
- [ ] Implement bounded-memory Parquet streaming and deterministic sanitized output.
- [ ] Implement bounded external ordering by `start_ms` if global replay is required.
- [ ] Add sanitized fixtures for week namespacing, nested/subagent session grouping, ordering, missing fields, mutation values and manifest/hash failures.
- [ ] Compare LRU/APP only on identical imported workload events. Do not synthesize missing instance placement or CoRE lifecycle.
- [ ] Keep issue #139 open until the importer and all required tests are merged.

## Evidence references

- Dataset card and license: https://huggingface.co/datasets/harvardMadsys/freeinference_agentic_trace
- Dataset release tree: https://huggingface.co/datasets/harvardMadsys/freeinference_agentic_trace/tree/main/release
- Reproduction source README: https://github.com/HarvardMadSys/freeinference_agentic_trace/blob/58e7fc5934b446b33b8eb9c5c28977eace4dc154/README.md
- Reproduction source schema: https://github.com/HarvardMadSys/freeinference_agentic_trace/blob/58e7fc5934b446b33b8eb9c5c28977eace4dc154/release/schema.py
