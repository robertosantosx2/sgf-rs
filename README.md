# SGF-RS — Semantic Gravity Fields in Rust

Independent, clean-room research implementation exploring bounded resident semantic memory, exact-source orbital persistence, and selective recall for long-context language-model runtimes.

**Status:** experimental Phase 1 implementation. This is not a production inference engine, not a drop-in KV-cache replacement, and not a reproduction of the unpublished parts of the Semantic Gravity Fields paper.

## Mandatory Rust standard

All contributions MUST follow [Beautiful Rust](https://github.com/morganlinton/BeautifulRust). See [RUST-STANDARDS.md](RUST-STANDARDS.md) for the binding project policy, required writing/review/porting skills, validation commands, and daily compliance audit/issue process.

When a task explicitly requests **“limpia, fija y da esplendor”** or is marked `-strict-`, the mandatory [STRICT clean-fix-polish procedure](docs/STRICT-CLEAN-FIX-POLISH.md) also applies. It defines how to remove ambiguity, fix decisions as enforceable contracts, and polish source comments and external documentation. Its repository documentation and code comments are maintained in English.

## Workspace

- `sgf-core`: validated domain types, ranges, provenance and fidelity labels.
- `sgf-field`: bounded recent window and fixed-capacity vector semantic field.
- `sgf-store`: append-only exact-source persistence with versioned framing and corruption checks.
- `sgf-recall`: deterministic lexical recall baseline, configurable write policy, and an initial rewrite-aware APP victim-selection policy.
- `sgf-cache`: versioned canonical KV compatibility manifests, injected cryptographic digest interface, chained prefix identity, in-process replica directory, pin-aware reclamation and source-pinned transfer commit primitives.
- `sgf-bench`: synthetic attention reference, single-pool and three-tier residency simulators, APP-aware HBM/host eviction, deterministic agentic trace generator and paired LRU/APP replay.
- `sgf-engine-observer`: safe telemetry codec, deterministic replay and bounded non-blocking queue.
- `sgf-engine-llm-asm`: safe scheduler work-row adapter and checked page-major K/V layout arithmetic; no native FFI or executor hook.
- `sgf-engine-strata`: metadata-only observation model for parked conversation checkpoints and atomic layer-split eligibility.
- `sgf-cli`: command-line ingest and store inspection.

See [Architecture](docs/ARCHITECTURE.md), [Algorithm](docs/ALGORITHM.md), [Implementation status](IMPLEMENTATION-STATUS.md), and the [research review](research/ALGORITHM-REVIEW.md). Runtime integration is being prepared for [TensorFold](docs/integrations/TENSORFOLD-ADAPTER.md), [Strata](docs/integrations/STRATA-ADAPTER.md) and [LLM.asm](docs/integrations/LLM-ASM-ADAPTER.md) under the shared [engine-neutral integration contract](docs/ENGINE-INTEGRATION-ARCHITECTURE.md). The multi-instance agentic KV work is tracked in the [CoRE/APP paper review](research/CORE-APP-REVIEW.md), [residency control-plane design](docs/MULTI-INSTANCE-KV-RESIDENCY.md), [adaptive eviction specification](docs/ADAPTIVE-PREFIX-PORTFOLIO.md), and [trace benchmark plan](docs/AGENTIC-KV-TRACE-BENCHMARK.md), and the [simulator usage and evidence boundary](docs/AGENTIC-KV-SIMULATOR.md).

## Build and test

Rust toolchain: 1.96.1 (declared MSRV: 1.91). From the repository root:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked
cargo doc --workspace --no-deps
cargo build --workspace --release --locked
bash -n scripts/msi_validate.sh
```

The workspace has no third-party Rust dependencies and forbids unsafe code.

## Evidence boundary

The prototype's centroid attention is exact only in the special case where all keys represented by a well are identical. Heterogeneous-key centroid attention is approximate. The merge weights are independent engineering hypotheses, not paper parameters. Recall is lexical, not semantic; write-gate signals are supplied by the caller and do not constitute a privacy classifier.

Not implemented: model K/V extraction, RoPE frame mapping, GQA/MQA/hybrid-attention adapters, exact causal KV restoration, GPU kernels, model-level long-context benchmarks, native runtime producers/transport, or live engine control. TensorFold's pool projection, llm.asm's scheduler/layout adapter and Strata's checkpoint observer model are host-side metadata contracts only; they do not read or move native KV tensors.

The paper's reported results are external claims and have not been independently reproduced here. The reported resident SGF state must not be confused with total model/process memory. Patent/IP review remains necessary; no patent clearance is implied.

## Storage and privacy

The orbital store currently uses FNV-1a for accidental-corruption detection, not cryptographic authenticity. It has no encryption, deletion, compaction, index, concurrent-writer protocol, or crash-tail repair. Do not store sensitive data in this experimental format.

## License

This project is distributed under the GNU Affero General Public License v3.0 (AGPL-3.0-only); see [LICENSE](LICENSE). Third-party works, if introduced later, retain their own licenses and notices. No third-party implementation is being relicensed by this repository.

## Research foundations and KV portfolio

The scientific starting point is Curtis Siemens, [*Fixed Memory, Long Context: Semantic Gravity Fields for Unmodified Language Models*](https://arxiv.org/abs/2612.17084), arXiv:2612.17084v1. The project also tracks the independent clean-room engineering reference [data2json/sgf](https://github.com/data2json/sgf), without copying its source or treating its reported results as SGF-RS evidence.

The broader exact-KV work is documented separately:
- [Research foundations and attribution](docs/RESEARCH-FOUNDATIONS-AND-ATTRIBUTION.md) — paper, independent implementation, mathematical hypotheses, evidence attribution and intellectual-property boundary.
- [LEONES KV research portfolio](docs/KV-RESEARCH-PORTFOLIO.md) — SGF, CoRE/APP, KVarN, QSA, TensorFold, Strata, llm.asm, tiering, persistence and benchmark work.
- [Semantic versus exact-KV boundaries](docs/SEMANTIC-AND-EXACT-KV-BOUNDARIES.md) — fidelity, identity, ownership, transfer and safety contracts.
- [CoRE/APP paper review](research/CORE-APP-REVIEW.md) — Ling et al., arXiv:2612.16206.
- [Research project index in LEONES](https://github.com/robertosantosx2/LEONES/blob/main/docs/research/RESEARCH-PROJECTS-INDEX.md) — cross-project source of truth.

**Architectural rule:** semantic wells are approximate representations; orbital records preserve source material; native KV blocks are exact runtime-owned tensor state. CoRE/APP coordinates exact-block residency and eviction. KVarN changes KV representation. QSA changes which entries attention reads. These mechanisms are complementary, not interchangeable.

## Workspace

- `sgf-core`: validated domain types, ranges, provenance and fidelity labels.
- `sgf-field`: bounded recent window and fixed-capacity vector semantic field.
- `sgf-store`: append-only exact-source persistence with versioned framing and corruption checks.
- `sgf-recall`: deterministic lexical recall baseline, configurable write policy, and an initial rewrite-aware APP victim-selection policy.
- `sgf-cache`: versioned canonical KV compatibility manifests, injected cryptographic digest interface, chained prefix identity, in-process replica directory, pin-aware reclamation and source-pinned transfer commit primitives.
- `sgf-bench`: synthetic attention reference, single-pool and three-tier residency simulators, APP-aware HBM/host eviction, deterministic agentic trace generator and paired LRU/APP replay.
- `sgf-engine-observer`: safe telemetry codec, deterministic replay and bounded non-blocking queue.
- `sgf-engine-llm-asm`: safe scheduler work-row adapter and checked page-major K/V layout arithmetic; no native FFI or executor hook.
- `sgf-engine-strata`: metadata-only observation model for parked conversation checkpoints and atomic layer-split eligibility.
- `sgf-cli`: command-line ingest and store inspection.

See [Architecture](docs/ARCHITECTURE.md), [Algorithm](docs/ALGORITHM.md), [Implementation status](IMPLEMENTATION-STATUS.md), and the [algorithm review](research/ALGORITHM-REVIEW.md). Runtime integration is being prepared for [TensorFold](docs/integrations/TENSORFOLD-ADAPTER.md), [Strata](docs/integrations/STRATA-ADAPTER.md) and [LLM.asm](docs/integrations/LLM-ASM-ADAPTER.md) under the shared [engine-neutral integration contract](docs/ENGINE-INTEGRATION-ARCHITECTURE.md). The multi-instance agentic KV work is tracked in the [residency control-plane design](docs/MULTI-INSTANCE-KV-RESIDENCY.md), [adaptive eviction specification](docs/ADAPTIVE-PREFIX-PORTFOLIO.md), [trace benchmark plan](docs/AGENTIC-KV-TRACE-BENCHMARK.md), and [simulator usage and evidence boundary](docs/AGENTIC-KV-SIMULATOR.md).

## Build and test

Rust toolchain: 1.96.1 (declared MSRV: 1.91). From the repository root:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked
cargo doc --workspace --no-deps
cargo build --workspace --release --locked
bash -n scripts/msi_validate.sh
```

The workspace has no third-party Rust dependencies and forbids unsafe code.

## Evidence boundary

The prototype's centroid attention is exact only in the special case where all keys represented by a well are identical. Heterogeneous-key centroid attention is approximate. The merge weights are independent engineering hypotheses, not paper parameters. Recall is lexical, not semantic; write-gate signals are supplied by the caller and do not constitute a privacy classifier.

Not implemented: model K/V extraction, RoPE frame mapping, GQA/MQA/hybrid-attention runtime integration, exact causal KV restoration, GPU kernels, model-level long-context benchmarks, native runtime producers/transport, or live engine control. TensorFold's pool projection, llm.asm's scheduler/layout adapter and Strata's checkpoint observer model are host-side metadata contracts only; they do not read or move native KV tensors.

The paper's reported results are external claims and have not been independently reproduced here. The reported resident SGF state must not be confused with total model/process memory. Patent/IP review remains necessary; no patent clearance is implied.

## Storage and privacy

The orbital store currently uses FNV-1a for accidental-corruption detection, not cryptographic authenticity. It has no encryption, deletion, compaction, index, concurrent-writer protocol, or crash-tail repair. Do not store sensitive data in this experimental format.

## License

This project is distributed under the GNU Affero General Public License v3.0 (AGPL-3.0-only); see [LICENSE](LICENSE). Third-party works, if introduced later, retain their own licenses and notices. No third-party implementation is being relicensed by this repository.
