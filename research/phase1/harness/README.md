# Phase 1 evaluation harness

This standard-library-only harness compares four retrieval strategies over the same session-scoped corpus:

- `full_context`: all source records in the session.
- `sliding_window`: the most recent configured number of records.
- `rag_lexical`: deterministic lexical top-k over original source chunks.
- `sgf_rs_current_lexical`: a Python parity model of the current `sgf-recall::rank_records` algorithm.

**Important:** the last arm is not a native Rust invocation. It mirrors the current Rust scorer (distinct case-insensitive whitespace terms, substring matching, descending score, ascending record-ID tie-break) so the harness can be developed without a new CLI/API. Native parity must be verified by a Rust integration test or a dedicated evaluation binary before results are labelled as native SGF-RS results.

The current recall implementation is lexical. The separate `phase1-vector-rank` binary exercises the SGF vector field over externally supplied embeddings; it is not yet wired into this harness. Neither the lexical arms nor synthetic vectors establish semantic generalization. A real semantic evaluation requires pinned embeddings from a documented model and comparison against exact-vector retrieval.

## Run

```sh
python3 research/phase1/corpus/generate.py --out /tmp/sgf-phase1 --seed 261222
cargo build --locked -p sgf-recall --bin phase1-rank
python3 research/phase1/harness/evaluate.py \
  --records /tmp/sgf-phase1/records.jsonl \
  --queries /tmp/sgf-phase1/queries.jsonl \
  --out /tmp/sgf-phase1/results \
  --partition heldout \
  --native-ranker target/debug/phase1-rank
```

The default held-out split is deterministic and session-level. Do not tune against held-out results. Outputs include per-query JSONL for each arm and a machine-readable aggregate summary.

Metrics include recall, precision, MRR, supported-answer rate, unanswerable false-positive rate, abstention rate, and recall/MRR by synthetic distance bucket. Timing is local harness wall-clock overhead, not model inference latency and not a performance claim.
