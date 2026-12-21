# Phase 1 Semantic Validation — Implementation Status

**Date:** 2026-12-22  
**Status:** Evaluation infrastructure implemented; real semantic evaluation pending pinned model embeddings and adversarial corpus expansion.  
**Mainline checkpoint:** `207839a58c5ab44cd198bfc5c483229c22f9d999`  
**Validated PR head:** `eb9f56b65391a167945d9689434acdf87be30151`  
**CI run:** https://github.com/robertosantosx2/sgf-rs/actions/runs/50927075566

## 1. Integrated work

- PR #169: versioned record/query schemas, deterministic synthetic corpus generator, and corpus unit tests.
- PR #173: native Rust batch adapters for the current lexical scorer and the SGF vector field, plus embedding provenance schema.
- PR #175: baseline evaluation harness, optional native lexical execution, vector-field comparison harness, pinned-revision embedding artifact generator, unit tests, and CI smoke campaigns.

All three PRs are merged into main.

## 2. CI evidence

The exact PR head `eb9f56b65391a167945d9689434acdf87be30151` passed the repository CI run linked above:

- `cargo fmt --all -- --check`
- Phase 1 corpus generator unit tests.
- Phase 1 evaluation harness unit tests.
- Build of both native Phase 1 evaluator binaries.
- Lexical evaluation smoke campaign.
- Native SGF vector-field smoke campaign.
- `bash -n scripts/msi_validate.sh`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace --locked`
- `cargo doc --workspace --no-deps`
- `cargo build --workspace --release --locked`

This is CI evidence for that exact PR head. It is not GPU, model-quality, or production-runtime validation.

## 3. Smoke-campaign results

### 3.1 Lexical retrieval smoke

Configuration: 12 synthetic sessions, 5 answerable facts per session, one unanswerable query per session; 72 queries total (60 answerable, 12 unanswerable); top-k 5; sliding window 8 records.

| Arm | Recall | MRR | Precision | Supported answer rate | Unanswerable false-positive rate |
|---|---:|---:|---:|---:|---:|
| Full context | 1.000 | 0.159 | 0.040 | 1.000 | N/A |
| Lexical RAG | 1.000 | 1.000 | 0.200 | 1.000 | 1.000 |
| SGF-RS current lexical (Python parity) | 1.000 | 1.000 | 0.200 | 1.000 | 1.000 |
| SGF-RS native lexical | 1.000 | 1.000 | 0.200 | 1.000 | 1.000 |
| Sliding window | 0.333 | 0.125 | 0.042 | 0.333 | 0.917 |

The native lexical arm matches the existing lexical implementation on this fixture. This does not establish semantic retrieval: query wording overlaps source wording by design. The 100% false-positive rate on unanswerable lexical queries exposes the lack of an abstention threshold in the current lexical path. Full-context retrieval-only false-positive and abstention metrics are not applicable.

### 3.2 Vector-field wiring smoke

Two synthetic orthogonal record vectors and two matching query vectors were evaluated with field capacity 2 and top-k 1. Exact dot-product retrieval and SGF vector-field retrieval both returned recall, MRR, and precision of 1.0.

No merge occurred (`estimated_merge_count=0`). This confirms the native adapter and harness wiring only. It does not test centroid approximation under memory pressure or the quality of a real embedding model.

## 4. What is implemented

- Deterministic corpus and query generation with stable IDs and ground-truth fact references.
- Session-level deterministic development/held-out partitioning.
- Full-context, sliding-window, lexical RAG, and current SGF lexical comparison.
- Native Rust invocation of `sgf_recall::rank_records`.
- Native `SemanticField` vector adapter with source provenance preserved across merges.
- Exact dot-product vector baseline over the same externally supplied embeddings.
- Optional embedding generation through `sentence-transformers`, with immutable model revision required.
- Embedding metadata validation and SHA-256 artifact checksums.
- Per-query JSONL and aggregate JSON output.

## 5. What remains before Phase 1 can pass

1. The initial embedding baseline is selected: `intfloat/multilingual-e5-small` at immutable revision `614241f622f53c4eeff9890bdc4f31cfecc418b3` (384 dimensions; use `passage: ` and `query: ` prefixes). Pin and record the runtime package versions for the actual run.
2. Generate embeddings for the full default corpus (200 sessions, 1,000 answerable queries and 200 unanswerable queries).
3. Run the frozen held-out split; keep development tuning separate.
4. Sweep field slot capacities and compare SGF vector-field retrieval with exact dot-product top-k on identical embeddings.
5. Expand the corpus with genuine paraphrase, negation, near-duplicate entity, multi-hop, repeated fact, contradiction, superseded/current version, and stale-answer-trap cases.
6. Add a calibrated abstention policy and report false-positive/false-negative trade-offs.
7. Repeat latency and storage measurements at least three times; distinguish embedding generation, ingestion, retrieval, and source rehydration costs.
8. Publish raw per-query results, aggregate tables, manifests, model provenance, hashes, and failure analysis.

The current synthetic smoke campaign is not the held-out semantic benchmark. No semantic acceptance gate has passed yet.

## 6. Stop/go decision

**GO:** continue with pinned embedding generation and adversarial corpus work.

**NO-GO:** do not claim SGF semantic superiority, memory savings, end-to-end inference improvement, or proceed to live TensorFold/Strata/llm.asm runtime integration on the basis of these smoke tests.

The next meaningful evidence milestone is the held-out evaluation of the SGF vector field against exact-vector retrieval using a pinned, documented embedding model.


## 7. Automated full-corpus campaign

A manual GitHub Actions workflow is now prepared at `.github/workflows/phase1-semantic-evaluation.yml`. Once merged, it can run the default 200-session corpus, generate pinned `multilingual-e5-small` embeddings, execute held-out lexical baselines, sweep SGF field capacities 1/4/8/16/24/32 against exact-vector retrieval, and upload the full reproducibility bundle as an Actions artifact.

The workflow has not yet been dispatched. Its output will be the first full held-out semantic campaign; CI smoke fixtures above remain wiring-only evidence.
