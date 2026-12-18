# Agentic KV trace admissibility audit — 2026-12-18

## Decision

Use **FreeInference Agentic Trace** as the first production-derived corpus candidate. Do not import raw message content. Implement a metadata-only streaming importer after pinning the exact dataset revision and verifying its release manifest and license file. Keep Weka and LMCache traces as secondary candidates pending a field-level content review.

This is a dataset admissibility and engineering assessment, not legal advice or a guarantee about rights in third-party source material.

## Primary candidate: FreeInference Agentic Trace

- Dataset: https://huggingface.co/datasets/harvardMadsys/freeinference_agentic_trace
- Source/reproduction repository: https://github.com/HarvardMadSys/freeinference_agentic_trace
- Declared license: CC-BY-4.0.
- Published corpus: 16 weeks (2026-05-17 through 2026-09-05), 12,002 sessions, 267 accounts, 14 agent harnesses, 1,186,582 LLM requests and 1,213,347 tool calls.
- Published fields include ordered session/request structure, request timing and latency, token usage, tool-call relationships, context mutations and block-level prefix hashes.
- The publisher explicitly states that message text, prompt text, tool results and raw identifiers are not released.
- Inputs are normalized with `o200k_base` and grouped into 16-token blocks. Partial final blocks are dropped.
- Block IDs are local to each week. A multi-week importer must use a composite identity such as `(release_week, block_id)`; IDs must not be joined across weeks without this namespace.
- The publisher exposes per-week manifests describing excluded sessions and exclusion reasons; importer provenance must retain these counts/reasons.

**Why selected:** it is production-derived, directly includes prefix-block identities and request/session timing, and does not publish message bodies. It is the strongest match for SGF's policy-replay workload without needing prompts or tool outputs.

**Pre-import gate:** pin an immutable dataset commit and release range; fetch and record the exact license text/hash and source revision; inspect week manifests and schema; confirm that the fields selected for import exclude account/user identifiers and all text/tool payloads. The repository/dataset-level CC-BY declaration does not automatically settle rights in every underlying provider or third-party artifact.

## Secondary candidate: Weka / CC Traces

- Dataset: https://huggingface.co/datasets/semianalysisai/cc-traces-weka-042026
- Declared dataset license: Apache-2.0.
- Published scope: 739 multi-turn traces and approximately 59,274 requests, including per-request KV block hashes.
- The published description says traces include full request/response sequences. This makes the corpus potentially valuable, but the message and tool payloads require a field-level privacy/provenance review before any redistribution or inclusion in this repository.
- Do not import prompt, response or tool text based only on the top-level dataset license tag.

## Secondary candidate: LMCache Agentic Dataset

- Dataset: https://huggingface.co/datasets/sammshen/lmcache-agentic-traces
- Declared dataset license: CC-BY-4.0.
- Published scope: 787 sessions and 24,881 iterations; intended for multi-turn KV-cache benchmarking.
- The dataset contains input messages. Its task-source repositories and model-output obligations must be reviewed independently. The top-level CC-BY declaration must not be interpreted as relicensing every embedded source artifact or model output.
- Suitable for a later replay experiment only after field-level provenance/privacy review.

## Not selected as primary

| Corpus | Declared terms / properties | Decision |
|---|---|---|
| `nebius/SWE-agent-trajectories` | CC-BY-4.0; 80,036 trajectories; underlying repository licenses vary and README calls out Llama 3.1 output-license obligations | Agent-behavior data, not a KV-block trace; not primary |
| `search-engine-bench/trajectories` | CC-BY-NC-SA-4.0 | Non-commercial/share-alike; not default general-purpose corpus |
| `nvidia/Open-SWE-Traces` | CC-BY-4.0; synthetic trajectories and source repository licenses vary | Useful for agent behavior, not production KV-cache evidence |

## Importer contract

The first importer should be metadata-only and streaming:

1. Pin dataset repo commit, release/week set, license text/hash, and importer version.
2. Keep session ID only as a dataset-local pseudonymous grouping key; do not retain user/account IDs.
3. Keep request order, timestamp/delay, input/output token counts, harness/model category if permitted, context-mutation flags, and prefix block hashes.
4. Namespace every block identity by week/release. Do not reinterpret these values as SGF `LogicalBlockId` or native engine KV handles.
5. Exclude all prompt/message text, tool arguments, tool results, generated content and raw identifiers.
6. Record excluded rows and manifest counts without copying excluded content.
7. Emit a versioned workload trace that can drive paired LRU/APP and CoRE+tiered replay; synthetic placement metadata must be explicitly labeled when not present in the source.
8. Keep simulator costs abstract. Do not claim TTFT, throughput, memory bytes or serving improvements from offline counters.

## Remaining verification before importer merge

- Pin the exact Hugging Face dataset commit and a bounded week selection suitable for CI fixtures.
- Verify the repository's exact LICENSE file and dataset card at that commit.
- Inspect the manifest schema and verify anonymization/exclusion fields.
- Confirm stable row ordering and block-ID scope.
- Build tiny sanitized fixtures containing no original text, identifiers or raw dataset payload.
- Add deterministic parser tests for week namespacing, session/request order, mutation handling, missing block hashes and manifest exclusions.

## Sources inspected

- FreeInference dataset card: https://huggingface.co/datasets/harvardMadsys/freeinference_agentic_trace
- FreeInference reproduction repository and data description: https://github.com/HarvardMadSys/freeinference_agentic_trace
- Weka dataset card: https://huggingface.co/datasets/semianalysisai/cc-traces-weka-042026
- LMCache dataset card: https://huggingface.co/datasets/sammshen/lmcache-agentic-traces
- SWE-agent dataset card: https://huggingface.co/datasets/nebius/SWE-agent-trajectories
- Search-SWE trace dataset: https://huggingface.co/datasets/search-swe/trajectories
- NVIDIA Open-SWE-Traces: https://huggingface.co/datasets/nvidia/Open-SWE-Traces

