# define Phase 1 semantic evaluation completion workstream

## Scope
Define the remaining Phase 1 work as an independently reviewable workstream. This PR is a protocol/acceptance contract, not a claim that the missing implementation or measurements are complete.

## Remaining deliverables
- Preserve the exact source commit, schema versions, generator version, seed, model ID/revision, preprocessing and runtime package lock.
- Make the corpus contract explicit: at least 200 complete conversations and at least 1,000 queries; keep answerable and unanswerable counts separately reported. The current generator's defaults produce 200 sessions, 1,000 answerable and 200 unanswerable queries (1,200 total), so documentation and gates must not ambiguously call this 1,000 total.
- Expand deterministic fixtures with paraphrase, negation, near-duplicate entities, multi-hop dependencies, repeated facts, explicit contradictions, superseded/current versions and stale-answer traps.
- Freeze a conversation-level development/held-out split and prove disjoint session IDs.
- Add source-rehydration arms: SGF-only and SGF retrieval plus original-source recovery.
- Report retrieval metrics (Recall@k, Precision@k, MRR), answer metrics (Exact Match, token F1), provenance/source-integrity, contradiction handling, abstention, and separated timing/storage measurements.
- Repeat latency/storage runs and publish raw per-query JSONL, aggregates, manifests, checksums and failure analysis.

## Acceptance gates
1. Deterministic regeneration produces identical hashes for fixed seed/runtime.
2. All schemas validate every emitted JSONL row; source/fact references resolve.
3. Development and held-out conversations are disjoint; no query-level leakage.
4. Contradictions and supersession are scored against explicit current-state ground truth.
5. Source-rehydration returns original source IDs and byte/record integrity evidence.
6. SGF is not accepted unless it is within pre-registered non-inferiority margins versus every required baseline on held-out data; thresholds must be specified before looking at the final holdout.
7. No semantic-quality or production claims from lexical-only or synthetic wiring smoke tests.

## Evidence boundary
The successful run 50934436406 remains a reproducible initial retrieval/field approximation campaign. It does not satisfy this expanded gate: the held-out corpus is small, lexical false-positive rate on unanswerable queries is 1.0, and vector-capacity parity at 32 slots has zero merges.

## Validation
Documentation-only. The implementation PRs that follow must add executable tests and run the complete pinned-model campaign before Phase 1 can be marked complete.
