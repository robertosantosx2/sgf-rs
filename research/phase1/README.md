# SGF-RS Phase 1 — semantic retrieval validation

This directory contains the reproducible Phase 1 protocol: deterministic source/query data, versioned schemas, lexical baselines, native SGF adapters, and embedding-backed vector-field evaluation.

## Evidence status

- Deterministic synthetic corpus generator: implemented.
- Full-context, sliding-window, and lexical RAG baselines: implemented.
- Current SGF-RS lexical recall: implemented and evaluated through native Rust adapter.
- SGF vector-field adapter over externally supplied embeddings: implemented.
- Exact dot-product baseline over the same embeddings: implemented.
- Pinned-model embedding artifact generator: implemented.
- Semantic quality on a real embedding model: NOT YET MEASURED.
- Adversarial contradiction, paraphrase, negation, and multi-hop benchmark: NOT YET COMPLETE.
- LLM answer quality, GPU savings, and live engine integration: NOT MEASURED.

## Full semantic campaign

The manual GitHub Actions workflow [Phase 1 Semantic Evaluation](../../.github/workflows/phase1-semantic-evaluation.yml) generates the default 200-session corpus, creates embeddings with the pinned multilingual-e5-small revision, runs held-out lexical baselines, sweeps SGF field capacities, and uploads the complete reproducibility bundle as a 30-day Actions artifact.

After this workflow is merged into `main`, start it from **Actions → Phase 1 Semantic Evaluation → Run workflow**. Defaults are 200 sessions, seed 261222, and field capacities 1, 4, 8, 16, 24, and 32. The hosted runner uses CPU inference; this is a retrieval/field approximation campaign, not an LLM inference or GPU-memory benchmark.

## Reproducibility rules

- Split by complete session, never by individual query.
- Tune only on development sessions; preserve held-out sessions for final evaluation.
- Pin model repository, immutable revision, preprocessing, pooling, normalization, runtime package versions, seed, and artifact hashes.
- Compare SGF vector-field retrieval with exact dot-product top-k over identical embeddings.
- Preserve per-query JSONL, aggregate JSON, corpus manifest, embedding manifest, and source provenance.
- Label smoke fixtures as wiring tests, not semantic evidence.
