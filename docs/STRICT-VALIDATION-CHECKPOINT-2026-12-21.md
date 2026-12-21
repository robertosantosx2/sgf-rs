# STRICT Validation Evidence Checkpoint — 2026-12-21

## Purpose

This record preserves the exact scope of the local MSI validation transcript supplied on 2026-12-21. It prevents a successful historical run from being attributed to a different or newer repository revision.

## Tested revision

- Repository: `robertosantosx2/sgf-rs`
- Local worktree: `~/logs/sgf-rs-msi-20261214T103547Z/repo`
- Branch shown by `git log`: `chore/rustfmt-lockfile-2026-12-14`
- HEAD tested: `a152908767ac64b3f76ee5b962f58e81c87a5797`
- Remote-tracking refs shown by the transcript: `origin/main` and `origin/HEAD` at that same commit.
- Working tree: `git status --short` produced no entries.
- `git diff --check`: passed (no diagnostics).

## Results recorded for that exact revision

| Gate | Command | Result |
|---|---|---|
| Formatting | `cargo fmt --all -- --check` | PASS |
| Lints | `cargo clippy --workspace --all-targets -- -D warnings` | PASS |
| Unit and doc tests | `cargo test --workspace --locked` | PASS — 19 unit tests passed, 0 failed; doc-test suites contained 0 tests |
| Rust documentation | `cargo doc --workspace --no-deps` | PASS |
| Release build | `cargo build --workspace --release --locked` | PASS |
| Diff whitespace/conflict check | `git diff --check` | PASS |
| Working tree cleanliness | `git status --short` | CLEAN |

The transcript showed the six workspace crates `sgf-core`, `sgf-field`, `sgf-store`, `sgf-recall`, `sgf-cli` and `sgf-bench` compiling/checking successfully. This statement is limited to the commands and output supplied for the tested commit.

## Current-main divergence

The current code-bearing mainline immediately before the documentation-only STRICT/research merges was `cb299b02666638f791391d7c07c1f69c3f455af6`.

GitHub comparison establishes:

- `a152908767ac64b3f76ee5b962f58e81c87a5797` → `966d58a82addee8b3faa53d328395fb420168494`: 135 commits ahead.
- `966d58a82addee8b3faa53d328395fb420168494` → `cb299b02666638f791391d7c07c1f69c3f455af6`: 2 commits ahead.
- Total code-bearing mainline divergence from the tested revision to `cb299b0`: 137 commits.

The intervening code history adds or changes substantial Rust components, including the `sgf-cache` crate, CoRE/APP and tiered residency simulators, event replay, engine-observer, Strata and llm.asm adapters, APP recall policy, semantic-field and storage behavior, and related integration contracts. The historical test transcript therefore does **not** validate those later changes.

The subsequent current `main` HEAD `46f7db74f713af6d33b94021d4adff0e275a6def` contains the merged documentation PR #165 on top of `cb299b0`; PR #165 changed documentation only and did not modify Rust source or runtime behavior.

## Evidence classification

- The supplied MSI transcript is **TESTED** for commit `a152908` only.
- It is not evidence that the current mainline is TESTED, CI-VALIDATED, GPU-VALIDATED, MODEL-QUALITY-MEASURED or BENCHMARKED.
- No current-main GitHub status checks were returned for the documentation merge commit at the time this record was written.
- The current mainline must be revalidated against its exact HEAD before any current-main validation claim is made.

## Required next validation

From a clean checkout/worktree of current `main`, record `git rev-parse HEAD` before running the STRICT gates:

```sh
git status --short
git diff --check
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked
cargo doc --workspace --no-deps
cargo build --workspace --release --locked
git status --short
```

If any command fails, preserve the complete log and exact HEAD, fix the root cause on a dedicated branch, and rerun the full gate sequence. Do not silently downgrade a failed gate or attach results to a different commit.


## Final current-main validation — 2026-12-21

A fresh MSI worktree was created from the fetched origin/main after PR #167 merged. The exact revision tested was:

- HEAD: `a3dab5668bbffb67adb6a96a8621464f13bdc4f9`
- Commit: `fix: include all workspace members in Cargo.lock (#167)`
- Worktree: `~/logs/sgf-rs-msi-20261214T103547Z/sgf-rs-strict-final-20261221`

The user-supplied terminal transcript records the following results for that exact HEAD:

| Gate | Command | Result |
|---|---|---|
| Diff integrity | `git diff --check` | PASS |
| Formatting | `cargo fmt --all -- --check` | PASS |
| Lints | `cargo clippy --workspace --all-targets -- -D warnings` | PASS — all 10 workspace crates checked |
| Tests | `cargo test --workspace --locked` | PASS — 252 tests passed, 0 failed; doc-test suites contained 0 tests |
| Rust documentation | `cargo doc --workspace --no-deps` | PASS — documentation generated for all 10 workspace crates |
| Release build | `cargo build --workspace --release --locked` | PASS |
| Final diff integrity | `git diff --check` | PASS |
| Final working-tree cleanliness | `git status --short` | CLEAN — no entries were printed |

The 252 passing tests comprise the unit and integration test suites across `sgf-bench`, `sgf-cache`, `sgf-core`, `sgf-engine-llm-asm`, `sgf-engine-observer`, `sgf-engine-strata`, `sgf-field`, `sgf-recall`, and `sgf-store`.

This establishes **STRICT-VALIDATED** for commit `a3dab5668bbffb67adb6a96a8621464f13bdc4f9`, limited to the commands above and the supplied terminal transcript. It does not establish GPU/runtime inference validation, model-quality evaluation, or performance benchmarking.
