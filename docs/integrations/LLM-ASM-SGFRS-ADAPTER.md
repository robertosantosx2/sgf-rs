# llm.asm scheduler adapter boundary

**Status:** ABI-mapped, source-verified, offline adapter crate; native runtime bridge not implemented.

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
- [PR #25](https://github.com/robertosantosx2/llm.asm/pull/25) introduces a request-aware transformer KV ops table for K/V writes and attention, plus opaque owner, slot and version fields in the transformer context. The contiguous backend remains the only registered implementation.
- [PR #26](https://github.com/robertosantosx2/llm.asm/pull/26) adds begin/commit/abort lifecycle callbacks around each forward pass, propagates backend errors and makes `run_tokens` stop rather than continue sampling after a failed transaction.

The latest upstream main checkpoint is `dd79ad00b1e0d6f222ee5c663f699b7361573fc6`. GitHub CI passed the complete native scheduler suite, both FAST_Q8 and legacy transformer assembly builds, Qwen3-0.6B generation and the GRUB ISO boot smoke. The transformer ops boundary still dispatches only to contiguous storage; no paged backend or executor connection is live.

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

The physical-pool, logical-slot and all-layer token-transaction owners now exist in NASM. The transformer now has an ops-table boundary with transaction lifecycle and error propagation, but only the contiguous implementation is registered; the paged storage owner is not yet connected to it or to the executor. The SGF crate must continue to treat page IDs, generations, offsets and pointers as runtime-owned opaque data. The Rust adapter does not mirror NASM page descriptors, expose page pointers, own K/V pools or infer durable identity from a physical page ID. Page borrows are synchronous; future observer events should carry copied metadata only.

The current SGF `SchedulerWork` mirror remains the 24-byte planning/completion metadata row. PRs #22 and #23 do not change that row and do not create an FFI requirement.

## Deliberate safety boundary

This crate does **not** link NASM symbols, declare FFI, own an arena, pass KV pointers, call `sb_plan`/`sb_complete`, or install an executor hook. It only translates copied metadata. That keeps the SGF workspace's `unsafe_code = forbid` policy intact and avoids pretending that a source-level ABI mirror is a live runtime integration.

The scheduler's `work.version` is the slot version and is carried into SGF's `slot_version`; it is not a scheduler ABI version. The SGF event's arena generation, event sequence and request key must be supplied by the future runtime owner. Sequence numbers must be monotonically increasing within an arena generation, and generation must advance when an arena is recreated.

## Next native integration gates

1. Add an all-layer token transaction: begin at the committed position, stage each layer's K and V, expose only the current layer's staged token to causal attention, then commit the length only when every layer succeeds. Abort must leave the committed length unchanged.
2. Add the request-aware transformer KV backend boundary, preserving the contiguous backend as the default and differential oracle.
3. Connect single-slot paged attention and prove token/logit parity before introducing scheduler batching.
4. Connect scheduler planning/completion to the executor; copy work rows before any mutation can invalidate them.
5. Emit planned/completed events only after successful scheduler transitions; preserve single-owner semantics and observer pointer isolation.
6. Define request-key assignment and arena-generation lifecycle at the executor boundary; do not derive identity from slot number alone.
7. Exercise the bridge against the native scheduler library and QEMU/runtime path, including stale slot versions, slot reuse, cancellation, queue saturation and dropped-event accounting.

The native producer and runtime validation remain pending. Source inspection confirms the current Qwen3 inference executor is not scheduler-backed: `run_tokens` in `01-qwen3-inference/main.asm` calls `transformer_forward` against the existing contiguous context KV cache, while the scheduler in `00-engine/runtime/scheduler` owns an independent paged arena and accepts opaque per-token KV payloads through `sb_complete`. A live bridge therefore needs an explicit KV representation/ownership design and executor refactor; observer instrumentation alone cannot connect these paths. Passing SGF-RS unit tests proves the copied ABI mapping and replay contract, not live LLM inference or scheduler performance.
