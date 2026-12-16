# llm.asm scheduler adapter boundary

**Status:** ABI-mapped, source-verified, offline adapter crate; native runtime bridge not implemented.

## Upstream anchor

The scheduler subsystem was integrated into `robertosantosx2/llm.asm` by PR [#14](https://github.com/robertosantosx2/llm.asm/pull/14), squash commit `3522596a2c73af16fede0ddc2e085dd97a8d3b07`. Its public NASM declarations are in `00-engine/runtime/scheduler/scheduler_abi.inc`. The scheduler is Linux x86-64 System V and has one mutation owner per arena.

The imported scheduler provides a fixed-pool paged KV arena, prefix sharing/COW, bounded radix-prefix retention, continuous prefill/decode planning, version-fenced completion and speculative verification. PR #14 deliberately leaves it isolated: no existing inference path is wired to it.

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

## Deliberate safety boundary

This crate does **not** link NASM symbols, declare FFI, own an arena, pass KV pointers, call `sb_plan`/`sb_complete`, or install an executor hook. It only translates copied metadata. That keeps the SGF workspace's `unsafe_code = forbid` policy intact and avoids pretending that a source-level ABI mirror is a live runtime integration.

The scheduler's `work.version` is the slot version and is carried into SGF's `slot_version`; it is not a scheduler ABI version. The SGF event's arena generation, event sequence and request key must be supplied by the future runtime owner. Sequence numbers must be monotonically increasing within an arena generation, and generation must advance when an arena is recreated.

## Next native integration gates

1. Add an executor-owned producer at the scheduler's actual plan/completion call sites. Copy each work row before any mutation can invalidate it.
2. Emit planned and completed events only after the scheduler operation they describe has succeeded; never infer completion from a plan.
3. Preserve the single-owner rule. The observer must not retain arena, slot, KV or token-buffer pointers.
4. Define request-key assignment and arena-generation lifecycle at the executor boundary; do not derive identity from slot number alone.
5. Exercise the bridge against the native scheduler library and QEMU/runtime path, including stale slot versions, slot reuse, cancellation, queue saturation and dropped-event accounting.

The native producer and runtime validation remain pending. Source inspection confirms the current Qwen3 inference executor is not scheduler-backed: `run_tokens` in `01-qwen3-inference/main.asm` calls `transformer_forward` against the existing contiguous context KV cache, while the scheduler in `00-engine/runtime/scheduler` owns an independent paged arena and accepts opaque per-token KV payloads through `sb_complete`. A live bridge therefore needs an explicit KV representation/ownership design and executor refactor; observer instrumentation alone cannot connect these paths. Passing SGF-RS unit tests proves the copied ABI mapping and replay contract, not live LLM inference or scheduler performance.
