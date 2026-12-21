# STRICT Engineering Procedure: Clean, Fix, and Polish

**Status:** Mandatory when explicitly requested by the user or when a task is marked `-strict-`.
**Normative language:** The words MUST, MUST NOT, SHOULD, and MAY are requirements terms.

This procedure adapts the LEONES engineering rule commonly invoked as “limpia, fija y da esplendor” to the SGF-RS Rust workspace. The trigger phrase remains recognizable; this document and all repository comments, code documentation, and project documentation MUST be written in English.

The purpose is not merely to format code or make tests pass. Treat the affected subsystem as something another engineer must be able to understand, verify, and maintain six months from now: what it does, what it does not do, why it exists, how it is exercised, what evidence supports its claims, and which decisions are now contractual.

## 1. Clean: remove ambiguity without destroying history

When cleaning a subsystem, reviewers and contributors MUST:

- Remove accidental duplication in implementation, tests, configuration, documentation, and contracts.
- Identify and eliminate obsolete code paths, stale names, dead compatibility layers, and temporary scaffolding when they are no longer part of a supported contract.
- Keep one canonical source of truth for each decision, invariant, schema, identity, and state transition.
- Prevent parallel implementations from silently introducing competing semantics for recall, scoring, eviction, persistence, provenance, benchmarking, or adapter behavior.
- Keep command runners and validation scripts narrow and purpose-specific.
- Align documentation with the behavior that actually exists.
- Distinguish active behavior from deprecated, historical, experimental, and planned material.

Cleaning MUST NOT erase useful history. Preserve design decisions, migration notes, test fixtures, benchmark inputs, and evidence when they explain a current boundary or support reproducibility. Remove ambiguity, not provenance.

## 2. Fix: turn decisions into enforceable contracts

A decision is not fixed merely because it appears in a discussion or a passing test. Contributors MUST convert important decisions into the smallest appropriate set of:

1. A canonical contract or type-level invariant.
2. A schema or versioned representation when interchange or persistence requires one.
3. A minimal implementation that owns the behavior.
4. Automated tests for normal behavior, boundaries, malformed input, and failure modes.
5. Explicit architectural invariants that prevent competing logic.
6. A repeatable audit or validation command where ongoing enforcement is useful.
7. Traceable evidence for claims that require execution or measurement.

Prefer Rust's type system, ownership, borrowing, `Option`, `Result`, enums, and standard traits to duplicated state, sentinel values, or loosely coordinated booleans. Keep APIs private by default and avoid accidental public compatibility commitments.

Expected failures MUST be represented as `Result` or `Option`, not hidden behind panics. Public fallible APIs MUST document their error conditions. Intentional panics and any safety-sensitive behavior MUST be justified and documented in accordance with [RUST-STANDARDS.md](../RUST-STANDARDS.md).

A test passing in isolation does not prove that the subsystem's architecture, compatibility, or evidence contract is fixed.

## 3. Polish: make the system understandable without private context

The implementation MUST explain itself to a maintainer who has not participated in the design discussion.

### 3.1 Source comments and rustdoc

Comments MUST explain intent, constraints, and non-obvious decisions; they MUST NOT merely translate the next line of code into prose.

Where relevant, explain:

- The problem the code solves.
- The canonical contract or invariant it relies on.
- Inputs, outputs, units, ownership, and lifetime assumptions.
- What the component deliberately does NOT do.
- Why a boundary exists and which layer owns the responsibility.
- Failure meaning, recovery expectations, and compatibility implications.
- Why introducing a second implementation or interpretation would be incorrect.

Public Rust items MUST have useful rustdoc. Document `# Errors`, `# Panics`, and `# Safety` sections wherever applicable. Examples SHOULD be executable doctests when practical. Keep comments and rustdoc in English.

### 3.2 External documentation

Every user-facing or operational surface MUST be reachable from the project documentation and explain, as applicable:

- Purpose and intended use.
- When it must not be used.
- Required inputs and their formats.
- Outputs, status meanings, and error behavior.
- Exact commands to build, test, inspect, or run it.
- Artifacts retained and how their provenance is identified.
- Its upstream/downstream contracts and ownership boundaries.
- What the implementation and its evidence do NOT demonstrate.
- Whether verification is static/CI-only or requires a real runtime or hardware.

Do not claim runtime integration, model behavior, performance, memory savings, correctness under hardware execution, or reproducibility unless the corresponding evidence exists. Label claims precisely as implemented, tested, CI-validated, measured, estimated, reviewed, or accepted.

## 4. Preserve one coherent architecture

SGF-RS MUST reuse existing canonical contracts rather than introducing a second calculator, state machine, identity scheme, scoring path, benchmark interpretation, or evidence authority to solve a problem already owned by another layer.

Each layer MUST validate or transport the information it owns; it MUST NOT silently reinterpret another layer's decision. Adapters MUST state whether they are metadata-only, test-only, or connected to a native runtime. A metadata contract MUST NOT be described as native tensor access or live execution.

For research and benchmark code, distinguish reference calculations, simulations, measurements, and external paper claims. Synthetic or simulated results MUST NOT be presented as runtime measurements. Preserve exact-source provenance and identify the origin and limitations of evidence.

When porting code, follow the mandatory Beautiful Rust `rust-port` process in [RUST-STANDARDS.md](../RUST-STANDARDS.md): inspect the original implementation and tests, characterize behavior before porting, design a Rust-native API, verify edge cases, and provide `PORTING.md` notes for the ported component.

## 5. Strict validation sequence

Before declaring a strict work item complete, contributors MUST inspect the working tree and the complete change set, then run the checks applicable to the changed surface.

For the full workspace, the required sequence is:

```bash
git status --short
git diff --check
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked
cargo doc --workspace --no-deps
cargo build --workspace --release --locked
```

If a check cannot run, record it as NOT RUN with the reason. Never infer success from another check or claim that CI ran a command unless the workflow evidence confirms it. CI is authoritative only for the checks it actually executes.

After validation:

- Review the final diff for accidental changes, generated noise, duplicated logic, stale references, and undocumented public surface.
- Confirm that tests exercise the intended contract rather than merely implementation details.
- Confirm that documentation describes the current code and its evidence boundaries.
- Preserve required evidence and remove only unintended working-tree residue.
- Record the inspected commit, commands, results, and remaining limitations.

Validation must not silently rewrite the checkout. Use check modes and explicit, reviewable changes.

## 6. Review and closure discipline

A strict review MUST cover the complete affected subsystem, not only the newest diff. Inspect related callers, tests, examples, manifests, lint configuration, CI, and documentation when they can change the correctness of the conclusion.

Report findings with concrete locations and classify them as **Must fix**, **Should fix**, or **Consider**. Each finding MUST cite the applicable project or published upstream rule, explain the consequence, and propose the smallest reasonable correction. Respect documented trade-offs and do not report subjective style preferences as defects.

Before opening an issue, search existing open issues. Update or reference an existing issue rather than creating a duplicate. Do not automatically rewrite code, close issues, or claim acceptance on behalf of maintainers.

A strict work item is complete only when:

- The canonical contract and ownership boundaries are clear.
- No accidental parallel implementation or contradictory documentation remains.
- Relevant invariants and edge cases are tested.
- Required checks pass, or every unrun check is explicitly recorded.
- Documentation and comments explain the behavior and limitations in English.
- Evidence has traceable provenance.
- The final state and remaining work are recorded reproducibly.

The priority is **coherence first, closure second, the next increment third**.

## 7. Relationship to the mandatory Rust standard

This procedure supplements, and does not replace, [RUST-STANDARDS.md](../RUST-STANDARDS.md) or the current upstream [Beautiful Rust](https://github.com/morganlinton/BeautifulRust) guidance. If requirements overlap, apply the stricter compatible requirement. If they conflict, record the conflict and resolve it explicitly rather than silently weakening either contract.

## 8. Source and adaptation

Adapted from the LEONES STRICT procedure:

- [Canonical STRICT procedure](https://github.com/robertosantosx2/LEONES/blob/83d0708c1bb5df66def3553a6994c5ae11dbd78c/docs/STRICT-LIMPIA-FIJA-ESPLENDOR.md)
- [STRICT clean/fix/polish operational rule](https://github.com/robertosantosx2/LEONES/blob/83d0708c1bb5df66def3553a6994c5ae11dbd78c/docs/STRICT-CLEAN-FIX-POLISH.md)

The source documents are referenced, not copied. This adaptation is specific to SGF-RS, its Rust workspace, its experimental status, and its evidence boundaries.
