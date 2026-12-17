# llm.asm scheduler adapter boundary

**Status:** ABI-mapped, source-verified, offline adapter crate; runtime paged-KV single-slot path is being added upstream, while SGF scheduler event production remains unimplemented.

## Upstream anchor

The scheduler subsystem was integrated into `robertosantosx2/llm.asm` by PR [#14](https://github.com/robertosantosx2/llm.asm/pull/14), squash commit `3522596a2c73af16fede0ddc2e085dd97a8d3b07`. Its public NASM declarations are in `00-engine/runtime/scheduler/scheduler_abi.inc`. The scheduler is Linux x86-64 System V and has one mutation owner per arena.

The imported scheduler provides a fixed-pool opaque-record KV arena, prefix sharing/COW, bounded radix-prefix retention, continuous prefill/decode planning, version-fenced completion and speculative verification. PR #14 deliberately leaves it isolated: no existing inference path is wired to it.

The scheduler has since gained additive structured-KV primitives:

- [PR #18](https://github.com/robertosantosx2/llm.asm/pull/18) adds checked page-major geometry and coordinate-to-byte-offset arithmetic.
- [PR #19](https://github.com/robertosantosx2/llm.asm/pull/19) selects the normative `[physical_page][layer][kv_head][token_in_page][head_dim]` layout, with separate K and V pools.
- [PR #20](https://github.com/robertosantosx2/llm.asm/pull/20) adds a bounded read-only page-span resolver using caller-supplied logical-page maps and lifetime generations.
- [PR #22](https://github.com/robertosantosx2/llm.asm/pull/22) adds paired physical K/V pools, page references, lifetime generations and full-page paired COW.
- [PR #23](https://github.com/robertosantosx2/llm.asm/pull/23) adds logical slot maps, exclusive page reservation, prefix clone, truncate/release and a committed-length visibility fence.
- [PR #24](https://github.com/robertosantosx2/llm.asm/pull/24) adds all-layer token transactions: begin, per-layer K/V staging, staged-token spans, commit-after-all-layers and abort without advancing committed length.
- [PR #25](https://github.com/robertosantosx2/llm.asm/pull/25) introduces a request-aware transformer KV ops table for K/V writes and attention, plus opaque owner, slot and version fields in the transformer context.
- [PR #26](https://github.com/robertosantosx2/llm.asm/pull/26) brackets every forward pass with begin/commit/abort hooks and propagates backend failures to `run_tokens`.
- [PR #27](https://github.com/robertosantosx2/llm.asm/pull/27) adds the paged transformer ops table and page-wise causal attention with one global softmax; its synthetic native test crosses a page boundary with fragmented physical page IDs.
- [PR #28](https://github.com/robertosantosx2/llm.asm/pull/28) is open and adds an opt-in `--paged-kv` single-slot Linux path, pool lifecycle, chat reset handling and real-model parity tests. It is not yet merged at this checkpoint.

The latest upstream `main` checkpoint is `31db6a3e3399475464dcbdc79bbc5254cd3be935` (PR #27 merged). PR #27's CI passed all native scheduler/backend regressions and Qwen3-0.6B QEMU smoke. PR #28's preceding CI run also passed `make all`, `make check-all`, the legacy transformer assembly build, 20-token Qwen3-0.6B contiguous/paged prefill-logit parity (max absolute and relative difference both zero), paged decode and chat reset. A follow-up run is validating the final stack-alignment adjustment.

## Implemented in SGF-RS

The `sgf-engine-llm-asm` crate mirrors the public `work` row as a pointer-free `#[repr(C)]` Rust value and validates its exact 24-byte layout:

| Field | Offset | Width |
|---|---:|---:|
| slot | 0 | 4 |
| kind | 4 | 4 |
| position | 8 | 4 |
| count | 12 | 4 |
| version | 16 | 8 |

It maps scheduler kinds `SB_PREFILL=1` and `SB_DECODE=2` to SGF observer `WorkKind`, and maps validated rows to/from `WorkPlanned` and `WorkCompleted` records. The observer codec remains the 68-byte little-endian v1 wire record. Tests cover layout, invalid sentinels, work-kind mapping, codec round-trip and exact planned/completed replay correlation.

## Structured-KV boundary and non-claims

The physical-pool, logical-slot and all-layer token-transaction owners now exist in NASM. The transformer now has a paged ops table and page-wise attention. PR #28 wires it into an opt-in single-slot Linux path; the default remains contiguous. This single-slot path uses structured pool/slot/transaction APIs directly and does not connect the scheduler's `sb_plan`/`sb_complete` batching interface. The SGF crate must continue to treat page IDs, generations, offsets and pointers as runtime-owned opaque data. The Rust adapter does not mirror NASM page descriptors, expose page pointers, own K/V pools or infer durable identity from a physical page ID. Page borrows are synchronous; future observer events should carry copied metadata only.

The current SGF `SchedulerWork` mirror remains the 24-byte planning/completion metadata row. PRs #22 and #23 do not change that row and do not create an FFI requirement.

## Deliberate safety boundary

This crate does **not** link NASM symbols, declare FFI, own an arena, pass KV pointers, call `sb_plan`/`sb_complete`, or install an executor hook. It only translates copied metadata. That keeps the SGF workspace's `unsafe_code = forbid` policy intact and avoids pretending that a source-level ABI mirror is a live runtime integration.

The scheduler's `work.version` is the slot version and is carried into SGF's `slot_version`; it is not a scheduler ABI version. The SGF event's arena generation, event sequence and request key must be supplied by the future runtime owner. Sequence numbers must be monotonically increasing within an arena generation, and generation must advance when an arena is recreated.

## Next native integration gates

1. Complete PR #28's final CI run and validate the opt-in single-slot path on the MSI before making hardware/performance claims. Keep the contiguous backend as the oracle.
2. Add a request/slot lifecycle owner to `run_tokens` that can admit, plan and complete scheduler work without bypassing the version fence. The current single-slot path directly begins/stages/commits tokens; it does not yet consume `sb_plan` rows.
3. Add an executor-owned SGF producer at the actual successful scheduler plan/completion transitions. Copy work rows before mutation and emit events only after the operation they describe succeeds.
4. Preserve the single-owner rule: observer records carry copied metadata only, never arena, slot, KV or token-buffer pointers.
5. Define request-key assignment and arena-generation lifecycle at the executor boundary; do not derive durable identity from slot number alone.
6. Prove multi-slot interleaving, fairness, cancellation, stale-version rejection, slot reuse and no cross-request KV contamination.
7. Exercise the bridge against native scheduler and QEMU/runtime paths, including queue saturation and dropped-event accounting.

The native SGF producer remains pending. Upstream now has an opt-in single-slot paged inference path under PR #28, but `run_tokens` still does not obtain work from `sb_plan` or report completions through `sb_complete`; the multi-request scheduler and observer bridge are separate future work. The Rust crate remains a pointer-free metadata adapter. Passing SGF-RS unit tests proves the copied ABI mapping and replay contract, not live scheduler-event production or multi-slot performance.
