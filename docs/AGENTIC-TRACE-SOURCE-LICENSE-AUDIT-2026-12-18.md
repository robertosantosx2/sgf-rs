# Agentic trajectory source and license audit — 2026-12-18

**Status:** preliminary source-screening research. Not legal advice, not a blanket redistribution approval, and not evidence of KV-cache reuse or serving latency.

## Decision summary

No reviewed source currently qualifies as a native KV-serving trace. The reviewed datasets expose agent conversations/actions and task metadata, not engine-confirmed KV block identities, exact prefix digests, cache residency, placement, transfer, pin, or hit/miss events.

A derived *agent-workload proxy* may be useful for request/turn shape experiments, but it must remain explicitly separate from a real KV trace. It cannot establish prefix hit rate, peer/host reuse, transfer cost, or TTFT.

## Candidate inventory

| Source | Published license/terms | Exposed material | SGF disposition |
|---|---|---|---|
| NVIDIA Open-SWE-Traces | Dataset card declares CC-BY-4.0; card says underlying task sources are Scale-SWE and SWE-rebench-V2 and lists repository license metadata | Agent messages, tools, task/repository metadata, trajectory IDs | Candidate for a filtered, derived workload proxy only. Require per-row SPDX allowlist and attribution; inspect model/tool content and source notices before retaining any payload. |
| Nebius SWE-agent-trajectories | Dataset card declares CC-BY-4.0; explicitly says each SWE-bench-extra repository's license at the time of commit must also be respected; notes Llama 3.1 License obligations for outputs | Full trajectory JSON, system/user/agent/tool observations, generated patches and evaluation logs | Candidate for a filtered proxy only. Exclude rows with unapproved source-repository license; do not assume CC-BY-4.0 overrides embedded third-party material or model-output terms. |
| NVIDIA SWE-Zero OpenHands trajectories | Dataset card declares CC-BY-4.0 and states source collections use MIT, Apache-2.0, BSD-2-Clause and BSD-3-Clause | Full conversation trajectories, repository/license metadata, model patches | Strongest initial candidate for a derived proxy, subject to verifying the exact dataset revision, per-row license field, upstream notices and privacy/security review. Still not a KV trace. |
| SWE-agent native trajectory format | Project documentation describes local experiment output as JSON `.traj` files with thought/action/observation turns | Locally generated traces from a user's own experiment | Preferred route for future first-party collection when consent, retention, redaction and dataset licensing are controlled. Not a public redistributable corpus by itself. |

## Source references

- NVIDIA Open-SWE-Traces dataset card: https://huggingface.co/datasets/nvidia/Open-SWE-Traces
- Nebius SWE-agent-trajectories dataset card: https://huggingface.co/datasets/nebius/SWE-agent-trajectories
- NVIDIA SWE-Zero OpenHands trajectories: https://huggingface.co/datasets/nvidia/SWE-Zero-openhands-trajectories
- SWE-agent trajectory output documentation: https://swe-agent.com/latest/usage/trajectories/

Dataset cards and metadata are mutable. Any future importer must pin an immutable dataset revision and record the exact license/card snapshot hash, dataset file hashes, importer version and source-row identifiers.

## Data minimization and privacy rules

1. Do not commit raw prompts, assistant reasoning, tool observations, source files, generated patches, credentials, environment variables, or repository contents to SGF-RS.
2. Do not infer consent to republish conversation content from public dataset availability.
3. Prefer a local, opt-in preprocessing pipeline that emits only the minimum workload fields needed for experiments: pseudonymous session key, request order, timestamp/think-time if present, message/token-length aggregates, rewrite/branch annotations where explicitly available, and provenance/license identifiers.
4. Use keyed pseudonymization for tenant/session identifiers. Never commit the secret key; document key rotation and ensure pseudonyms cannot be reversed from repository artifacts.
5. Keep original dataset row IDs only as provenance references when the source terms permit it; do not retain user-identifying metadata.
6. Treat model-generated reasoning and tool outputs as potentially sensitive/untrusted payloads. The default importer should discard them after extracting permitted aggregates.
7. Record a per-row allowlist decision. Unknown, missing, custom, non-commercial, or incompatible licenses are excluded by default.

## Why this cannot yet drive KV-cache claims

The candidate datasets do not provide the engine facts required by the benchmark schema: tokenizer/model compatibility fingerprint, tokenized exact prefix identity, KV layout/dtype, actual request-to-instance placement, cache lookup frontier, replica residency, transfer events, or measured serving timings. Re-tokenizing conversation text would create a new synthetic workload under a chosen tokenizer; it would not recover the original engine's KV identities or observed cache behavior.

Therefore:
- A derived proxy may compare deterministic policy behavior under declared synthetic assumptions.
- Prefix IDs created by an importer must be labeled synthetic and scoped to the derived trace.
- No cache hit-rate, TTFT, bandwidth, transfer, or production workload claim may be based on these proxies.
- Real KV evaluation requires consented first-party runtime telemetry or a source explicitly publishing the necessary serving/cache events.

## Next gate

Before an importer is merged, implement a dry-run inventory mode that reads dataset metadata only, pins a revision, verifies per-row license allowlisting, reports excluded-row reasons, and emits no prompt/tool text. Then add a minimized aggregate proxy exporter with deterministic hashes and tests proving that raw message content is absent from output. Keep the issue open until that pipeline and its provenance manifest are validated.
