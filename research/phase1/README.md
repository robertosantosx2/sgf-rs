# SGF-RS Phase 1 — semantic retrieval validation

This directory contains the reproducible Phase 1 evaluation protocol. It currently provides deterministic synthetic data, versioned JSON schemas, and retrieval baselines.

## Evidence status

- Corpus generation: implemented in Python standard library.
- Full-context and sliding-window baselines: implemented.
- Lexical RAG baseline: implemented.
- Current SGF-RS lexical scorer parity arm: implemented as a Python reference model; native Rust execution is not yet wired into the harness.
- Semantic embedding retrieval: NOT IMPLEMENTED.
- Model answer evaluation: NOT IMPLEMENTED.
- Natural-language generalization: NOT ESTABLISHED.

Do not call the current lexical arm semantic retrieval. The existing `sgf-recall` implementation is lexical; the vector field is a separate approximate mathematical primitive and has no production embedding adapter or query-to-source retrieval pipeline.

## Reproducibility

Use a fixed seed and preserve the generated manifest, source/query JSONL, per-query results, aggregate summary, tool versions, and SHA-256 checksums. Split by session to prevent leakage. Tune only on development sessions; use held-out sessions once the protocol is frozen.

## Next implementation gate

Add a native Rust adapter that calls the actual `sgf-recall::rank_records` implementation and compares its result IDs against the parity arm. Then add a separately versioned embedding provider and semantic retriever; do not silently substitute lexical matching for embeddings.
