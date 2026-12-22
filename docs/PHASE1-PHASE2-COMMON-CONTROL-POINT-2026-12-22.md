# establish common Phase 1 and Phase 2 control point

## Purpose
Create a single integration index for the Phase 1 semantic-evaluation completion work and Phase 2 joint-simulator work.

## Current baseline
- Mainline: `c3f77f41bf885ca40e254e20293efa024feb339d`.
- Phase 1 initial reproducible campaign: [run 50934436406](https://github.com/robertosantosx2/sgf-rs/actions/runs/50934436406), SUCCESS.
- Phase 1 is an initial validation milestone, not a passed semantic acceptance gate.
- Existing simulator foundation is present, but physical byte/time models, full policy matrix and ablations remain incomplete.

## Parallel workstreams
- [Phase 1 expansion contract](PHASE1-EXPANSION-WORKSTREAM-2026-12-22.md): corpus/adversarial coverage, conversation split, source rehydration, answer/provenance metrics, non-inferiority gate.
- [Phase 2 simulator contract](PHASE2-SIMULATOR-WORKSTREAM-2026-12-22.md): resource model, deterministic event replay, policy matrix, CoRE/APP/KVarN/QSA ablations and reproducible evidence.

## Integration order
1. Merge Phase 1 and Phase 2 contracts independently after CI.
2. Rebase implementation PRs on this common point; keep Phase 1 data/evaluation changes independent from Phase 2 simulator changes.
3. Merge only green, reviewable implementation PRs. Avoid combining semantic evaluation and simulator mechanics in one PR.
4. Run the common checkpoint workflow and record exact main SHA, workflow run, artifact IDs and hashes.
5. Update this document with measured status only; never promote a planned, synthetic or abstract metric to TESTED/MEASURED.

## Current decision
**Phase 1:** continue; acceptance gate not passed.

**Phase 2:** design contract established; implementation/validation remains open.

This document is an integration index, not a completion claim.
