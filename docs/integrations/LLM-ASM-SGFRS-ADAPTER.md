# llm.asm scheduler adapter boundary

**Status:** ABI-mapped, source-verified, offline adapter crate; native runtime bridge not implemented.

## Upstream anchor

The scheduler subsystem was integrated into `robertosantosx2/llm.asm` by PR [#14](https://github.com/robertosantosx2/llm.asm/pull/14), squash commit `3522596a2c73af16fede0ddc2e085dd97a8d3b07`. Its public NASM declarations are in `00-engine/runtime/scheduler/scheduler_abi.inc`. The scheduler is Linux x86-64 System V and has one mutation owner per arena.

The imported scheduler provides a fixed-pool opaque-record KV arena, prefix sharing/COW, bounded radix-prefix retention, continuous prefill/decode planning, version-fenced completion and speculative verification. PR #14 deliberately leaves it isolated: no existing inference path is wired to it.

The scheduler has since gained additive structured-layout primitives:

- [PR #18](https://github.com/robertosantosx2/llm.asm/pull/18) adds checked page-major geometry and coordinate-to-byte-offset arithmetic.
- [PR #19](https://github.com/robertosantosx2/llm.asm/pull/19) selects the normative `[physical_page][layer][kv_head][token_in_page][head_dim]` layout, with separate K and V pools.
- [PR #20](https://github.com/robertosantosx2/llm.asm/pull/20) adds a bounded read-only page-span resolver using caller-supplied logical-page maps and lifetime generations.

The latest upstream main commit at this checkpoint is `90928a052b82bd27a5b08a2435e1b6d6f1008ae4`; its GitHub CI all-phases build and Qwen3-0.6B QEMU smoke checks passed. These primitives do not allocate structured K/V pools, attach them to scheduler ownership/COW, or connect transformer attention.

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

The structured layout and span helpers are NASM-side primitives only. The SGF crate must continue to treat their page IDs, generations, offsets and pointers as opaque runtime data supplied by a future executor owner. The Rust adapter does not mirror NASM page descriptors, expose page pointers, own K/V pools or infer a durable identity from a physical page ID. The page-span borrow is synchronous and read-only; any future observer event should carry copied metadata only.

The current SGF `SchedulerWork` mirror remains the 24-byte planning/completion metadata row. The new KV geometry/span helpers do not change that row and do not create an FFI requirement.

## Deliberate safety boundary

This crate does **not** link NASM symbols, declare FFI, own an arena, pass KV pointers, call `sb_plan`/`sb_complete`, or install an executor hook. It only translates copied metadata. That keeps the SGF workspace's `unsafe_code = forbid` policy intact and avoids pretending that a source-level ABI mirror is a live runtime integration.

The scheduler's `work.version` is the slot version and is carried into SGF's `slot_version`; it is not a scheduler ABI version. The SGF event's arena generation, event sequence and request key must be supplied by the future runtime owner. Sequence numbers must be monotonically increasing within an arena generation, and generation must advance when an arena is recreated.

## Next native integration gates

1. Implement the structured page-pool owner in NASM: paired K/V allocation, logical page maps, page generations, refcounts/COW, and transactional token staging/commit. Keep the opaque-record ABI unchanged.
2. Add the request-aware transformer backend boundary, preserving the contiguous backend as the default and oracle.
3. Connect single-slot paged attention and prove token/logit parity before introducing scheduler batching.
4. Add an executor-owned producer at the actual plan/completion call sites. Copy each work row before any mutation can invalidate it.
5. Emit planned/completed events only after successful scheduler transitions; preserve single-owner semantics and observer pointer isolation.
6. Define request-key assignment and arena-generation lifecycle at the executor boundary; do not derive identity from slot number alone.
7. Exercise the bridge against the native scheduler library and QEMU/runtime path, including stale slot versions, slot reuse, cancellation, queue saturation and dropped-event accounting.

The native producer and runtime validation remain pending. Source inspection confirms the current Qwen3 inference executor is not scheduler-backed: `run_tokens` in `01-qwen3-inference/main.asm` calls `transformer_forward` against the existing contiguous context KV cache, while the scheduler in `00-engine/runtime/scheduler` owns an independent paged arena and accepts opaque per-token KV payloads through `sb_complete`. A live bridge therefore needs an explicit KV representation/ownership design and executor refactor; observer instrumentation alone cannot connect these paths. Passing SGF-RS unit tests proves the copied ABI mapping and replay contract, not live LLM inference or scheduler performance.
