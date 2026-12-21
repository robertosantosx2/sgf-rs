# Phase 1 synthetic corpus

Generate a deterministic fixture with:

```sh
python3 research/phase1/corpus/generate.py --out /tmp/sgf-phase1 --seed 261222
```

The default produces 200 sessions, 1,000 answerable fact queries, 200 unanswerable queries, and 1,000 fact-bearing records plus 4,000 distractor records. The corpus is synthetic and is not evidence of natural-language semantic generalization.

The generator uses only the Python standard library. Repeating the same command with the same Python major/minor version and seed produces byte-identical JSONL and manifest output.

Queries are grouped by session. Evaluation splits MUST be made at session level to avoid leakage. The distance bucket is derived from the target record's position in the generated stream; it is a synthetic position proxy, not a token-distance measurement.

The corpus intentionally starts with exact-answer, entity, identifier, numeric, temporal, relational, and revision-shaped facts. More adversarial contradiction, negation, paraphrase, and multi-hop cases must be added before claiming broad semantic coverage.
