# Mandatory Rust engineering standard

**Status: mandatory for every contribution to SGF-RS.**

SGF-RS adopts [Beautiful Rust](https://github.com/morganlinton/BeautifulRust) as its required Rust engineering standard. This is normative, not optional. Apply it when designing, writing, reviewing, refactoring, testing, documenting, and porting Rust code.

## Required upstream guidance

- [rust-best-practices](https://github.com/morganlinton/BeautifulRust/blob/main/skills/rust-best-practices/SKILL.md): mandatory for every Rust change.
- [rust-review](https://github.com/morganlinton/BeautifulRust/blob/main/skills/rust-review/SKILL.md): mandatory review of every changed Rust file, crate, and PR diff. Findings must be prioritized, cite a rule and location, show a concrete fix, and include what is already good. Review is a report, not an automatic rewrite.
- [rust-port](https://github.com/morganlinton/BeautifulRust/blob/main/skills/rust-port/SKILL.md): mandatory whenever code is ported into Rust. Read the original implementation and tests, port/characterize tests first, design a Rust-native API, verify behavior, and provide PORTING.md notes.
- [lints/lints.toml](https://github.com/morganlinton/BeautifulRust/blob/main/lints/lints.toml) and [lints/clippy.toml](https://github.com/morganlinton/BeautifulRust/blob/main/lints/clippy.toml): machine-checkable lint baseline. Evaluate additions against the workspace MSRV, library/application boundaries, and documented invariants; do not blindly copy conflicting settings.

Beautiful Rust synthesizes guidance from the Google Rust Style Guide, Rust API Guidelines, Effective Rust, Rust Design Patterns, and Microsoft's Pragmatic Rust Guidelines. Reviews must use current upstream versions and record material changes in this policy.

## Non-negotiable contribution rules

1. Rust-native design: model invariants in types; prefer ownership, borrowing, Option, Result, enums, and standard traits over transliterated patterns or sentinel values.
2. API discipline: private by default; document public items and applicable Errors, Panics, Safety sections; use idiomatic borrowed types; avoid public bool parameters and accidental API commitments.
3. Errors and panics: expected failures are Result/Option, not panics. Intentional panics must be justified and documented where reachable. Do not silence lints without a narrow, reasoned exception.
4. Safety: unsafe Rust remains forbidden by the workspace unless a separately reviewed design decision changes that policy. Any proposal requires a soundness argument and explicit safety review.
5. Tests and behavior: test behavior and edge cases; preserve observable behavior during refactors and ports unless a deliberate change is documented.
6. Documentation: keep rustdoc and project documentation accurate. Never claim model/runtime, performance, memory, or hardware behavior that has not been demonstrated.
7. Performance: measure before optimizing; preserve correctness and explain algorithmic trade-offs.
8. Tooling: run formatting, Clippy with warnings denied, workspace tests, documentation checks, and release build. CI is authoritative only for checks it actually runs; never claim an unrun check passed.

## Required validation

Expected validation sequence:

- cargo fmt --all -- --check
- cargo clippy --workspace --all-targets -- -D warnings
- cargo test --workspace --locked
- cargo doc --workspace --no-deps
- cargo build --workspace --release --locked

CI must enforce formatting rather than silently rewriting the checkout, and run the applicable checks. Any intentional lint exception must be narrow, justified in source, and called out in review. The current len_without_is_empty exception is deliberate because the validated range type cannot represent an empty range.

## Daily compliance audit and issue policy

Every day, audit all Rust code currently in the repository against the current upstream Beautiful Rust skills, not only the latest commit. Also inspect new/changed Rust files and relevant Cargo, test, documentation, and CI changes.

For each concrete discrepancy:
- Open a GitHub issue in robertosantosx2/sgf-rs with a specific title, affected file/line or scoped area, exact Beautiful Rust rule and source, why it conflicts, severity (Must fix, Should fix, or Consider), and a minimal proposed correction.
- Include audit date, inspected commit SHA, and whether formatting, Clippy, tests, and docs were actually run.
- Search existing open issues first; update/reference an existing issue rather than creating duplicates.
- Do not issue subjective preferences unsupported by a published rule, intentional documented trade-offs, or false positives. Explain exclusions in the audit result.
- Do not modify code, push commits, or close issues automatically. The audit reports discrepancies and creates issues; maintainers decide and implement fixes.
- If no discrepancy is found, report a clean audit with inspected commit SHA. A clean audit does not replace CI.

## STRICT clean-fix-polish procedure

When the user explicitly requests **“limpia, fija y da esplendor”** or marks work as `-strict-`, the repository MUST follow the project-specific STRICT procedure in [docs/STRICT-CLEAN-FIX-POLISH.md](docs/STRICT-CLEAN-FIX-POLISH.md). This is a mandatory engineering procedure, not a formatting-only pass.

In brief: **Clean** removes accidental duplication and ambiguity while preserving useful history and evidence; **Fix** turns decisions into canonical contracts, invariants, tests, and repeatable validation; **Polish** makes implementation comments, rustdoc, and external documentation explain intent, boundaries, limitations, and operation in English. The procedure also requires coherent architecture, evidence provenance, complete affected-subsystem review, explicit validation results, and reproducible closure.

This STRICT procedure supplements Beautiful Rust; it does not weaken or replace any requirement above.

## Scope and licensing

This file links to and adopts upstream guidance; it does not copy or relicense Beautiful Rust skill text. SGF-RS remains AGPL-3.0-only. Beautiful Rust states that its own skills and lint configuration are MIT licensed; preserve attribution and third-party licenses if material is later vendored.

## Source

- https://github.com/morganlinton/BeautifulRust
- https://github.com/morganlinton/BeautifulRust/blob/main/README.md
- https://github.com/robertosantosx2/LEONES/blob/83d0708c1bb5df66def3553a6994c5ae11dbd78c/docs/STRICT-LIMPIA-FIJA-ESPLENDOR.md
- Last policy review: 2026-12-21
