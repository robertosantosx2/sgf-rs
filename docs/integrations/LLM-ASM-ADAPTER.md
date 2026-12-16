# LLM.asm adapter dossier

**Status:** SGF-RS has a safe host-side scheduler work-row adapter and checked page-major layout arithmetic; no NASM producer, FFI, or executor integration is implemented.  
**Runtime:** [alesha-pro/llm.asm](https://github.com/alesha-pro/llm.asm).  
**LEONES evidence:** [Qwen3-0.6B context report](https://github.com/robertosantosx2/LEONES/blob/main/docs/benchmarks/llm-asm-qwen3-0.6b-context-2026-11-25.md), [AVX-VNNI artifact manifest](https://github.com/robertosantosx2/LEONES/blob/main/research/experiments/qwen3-batched-prefill-avx-vnni-integration-20261203/ARTIFACT-MANIFEST.md).

## 1. Source evidence and scope

The paged scheduler was imported into `robertosantosx2/llm.asm` main by [PR #14](https://github.com/robertosantosx2/llm.asm/pull/14), squash commit `3522596a2c73af16fede0ddc2e085dd97a8d3b07`. SGF-RS pins that exact ABI revision in `SCHEDULER_REVISION`. Fork PR #15 records the Qwen3 executor integration gap, PR #16 specifies the page-major K/V layout proposal, and PR #17 adds the OVMF retry cleanup regression. The scheduler ABI is now present in the fork; the remaining blocker is connecting it safely to the existing transformer K/V path.

Relevant files:

- `00-engine/runtime/scheduler/README.md`: design and call sequence for paged KV, prefix sharing, continuous batching and speculative verification.
- `scheduler_abi.inc`: public NASM ABI, structures and error codes.
- `radix.inc`: compressed token edges, page references, pin-aware leaf eviction and prefix publish/match.
- `scheduler.asm`: scheduler entrypoints and work planning.
- `shared/transformer.asm`: actual K/V production and model-family descriptors; Qwen3.5 hybrid layers use KV only for full-attention layers while DeltaNet layers maintain recurrent/conv state.

## 2. Existing native cache contract

The scheduler exposes:

- `sb_create(blocks, slots, max_tokens, kv_bytes_per_token, cache_nodes)`;
- `sb_extend`, `sb_truncate`, `sb_clone`, `sb_release`;
- `sb_publish`, `sb_match`, `sb_evict`;
- `sb_admit`, `sb_plan`, `sb_complete`;
- `sb_verify_tree`, `sb_verify_sample`.

The arena has a fixed physical page pool, per-slot page tables, physical refcounts, cache refcounts, a radix tree and per-page last-use metadata. The page size is **16 tokens**. The executor supplies opaque K/V bytes per token; the scheduler does not infer the record width or tensor layout.

The ABI explicitly states one mutation owner per arena. An executor must finish reading borrowed `sb_kv` pointers before mutating that arena. Work rows carry a slot version; `sb_complete` rejects stale slot/version/position work after cancellation, rollback or slot reuse.

The radix cache publishes compressed token edges and matches the longest prefix. A shared partially filled tail is copy-on-write on its next write. Cache eviction trims unpinned leaves while preserving ancestors of retained paths.

## 3. Adapter boundary

The first integration should be a native observer/policy hook around scheduler events, not a second allocator:

1. On model/arena creation, register the compatibility manifest and opaque arena generation.
2. On prompt tokenization, pass canonical token IDs and session identity to SGF policy.
3. Use `sb_match` as the authoritative exact-prefix lookup.
4. On publish, report the actual retained prefix length from `sb_publish`.
5. On `sb_plan`/`sb_complete`, report active slots, positions and versions so APP cannot evict in-flight work.
6. On memory pressure, SGF may rank only unpinned radix leaves or inactive slot prefixes; `sb_evict` remains the physical reclamation operation.
7. Invalidate all arena-scoped handles when `sb_destroy` or model reload occurs.

Do not call `sb_evict` for every APP victim: APP ranks session-level retention while radix eviction reclaims eligible leaf nodes/pages. The mapping from a logical session suffix to one or more radix leaves must be explicit and tested.

## 4. Identity and model-family constraints

The manifest must include the model header and weight digest, tokenizer digest, chat template, context/position semantics, K/V record width and layout, page size, layer map, KV heads/head dimension, dtype/quantization, RoPE configuration, backend and arena generation.

For Qwen3-0.6B and other all-full-attention configurations, the adapter can map the full K/V record stream when the engine reports its exact layout.

For Qwen3.5 hybrid models, `shared/transformer.asm` documents that only full-attention layers use KV cache; DeltaNet layers have recurrent `S` and convolution state. Those non-KV states must not be treated as ordinary prefix pages. Until a family-specific state adapter exists, disable SGF-controlled retention for unsupported hybrid state and preserve the engine's native reset/restore behavior.

The opaque `kv_bytes_per_token` ABI is not enough to prove cross-model or cross-runtime compatibility. It is an allocation width, not a semantic layout descriptor.

## 5. CoRE and APP mapping

- CoRE logical blocks can map to native 16-token physical pages only when token block alignment and the scheduler's actual retained prefix are reported. Do not assume one SGF block equals one scheduler page if partial radix edges exist.
- Multiple radix edges may refer to the same physical page; deduplicate by physical page identity before counting bytes or proposing duplicate reclamation.
- The scheduler already tracks physical refs and cache refs. SGF must not create another reference count or release physical pages itself.
- APP observes request/session prompt rewrites and ranks inactive logical suffixes. The scheduler confirms that the corresponding radix leaf is unpinned and not an ancestor required by another retained path.
- Active slots and in-flight work rows are never APP eviction candidates.
- Speculative verifier draft slots have independent ownership and must not be reclaimed before verification/rollback completes.

## 6. ABI and language boundary

SGF-RS forbids unsafe Rust and currently has no native FFI layer. Do not bypass that policy with unreviewed raw pointers.

The initial integration choices are:

1. **Preferred first step:** a small NASM-side adapter emits versioned, bounded event records to a local control channel; SGF-RS consumes them and returns advisory policy decisions. The scheduler remains single-owner and all native calls stay in NASM.
2. **Alternative:** an explicitly reviewed C ABI shim with copied/validated descriptors and a separate safety exception decision. This requires revisiting the workspace's unsafe-code policy and is not authorized by this dossier.
3. A JSON/stdio replay adapter is suitable for offline traces, not a per-token hot path.

Any event transport must include ABI version, arena generation, request sequence and slot version. Unknown versions or stale generations become misses/no-op decisions.

## 7. Tests required before enabling the adapter

1. Exact match and publish prefix lengths for full and partial 16-token pages.
2. Copy-on-write for a shared partial tail.
3. Multiple radix edges referencing one physical page do not double-count memory.
4. Pinned leaves and ancestors survive SGF candidate ranking.
5. Active slot cancellation invalidates stale work completions.
6. Speculative verification keeps draft/target KV alive until commit or rollback.
7. Arena destruction/recreation invalidates all previous handles.
8. Qwen3.5 hybrid state is rejected unless a separate recurrent-state contract is supplied.
9. Fresh prefill and matched-prefix continuation produce identical native logits/KV.
10. Sanitizer/native differential tests for the NASM scheduler remain green.

## 8. Integration stages

- **L0 — pin target:** complete; the fork scheduler ABI is pinned to PR #14 merge `3522596a`.
- **L1 — offline work-row adapter:** complete for plan/complete metadata; SGF-RS validates the 24-byte `work` ABI and round-trips it through the safe observer codec.
- **L1b — page-major K/V layout arithmetic:** complete as a host-side checked calculator for separate K/V planes using `[page][layer][kv_head][token_in_page][head_dim]`.
- **L2 — native executor/observer hook:** not implemented. The transformer still uses its existing contiguous K/V path.
- **L3 — APP advisory mode:** not integrated; scheduler pins, references and radix reachability remain authoritative.
- **L4 — native eviction:** not implemented; SGF cannot call `sb_evict` or mutate the scheduler arena.

These host-side slices do not establish native runtime integration or numerical equivalence. LEONES CPU inference/context and AVX-VNNI results are not SGF cache integration evidence.

## 9. Target-fork readiness: scheduler ABI is now present in the fork main

The earlier blocker is resolved. The fork now contains the paged scheduler through [PR #14](https://github.com/robertosantosx2/llm.asm/pull/14), squash commit `3522596a2c73af16fede0ddc2e085dd97a8d3b07`. The safe SGF-RS work-row adapter pins that revision and validates the 24-byte `work` ABI.

[PR #15](https://github.com/robertosantosx2/llm.asm/pull/15) records the source-audited executor gap. [PR #16](https://github.com/robertosantosx2/llm.asm/pull/16) specifies the additive page-major K/V layout and ABI proposal. Neither changes the runtime executor.

The current transformer still uses its existing contiguous K/V cache, while the scheduler stores opaque per-token records in its own page pool. The next implementation must define an explicit layout-aware executor boundary and preserve the contiguous backend as the reference/fallback. Physical page IDs must come from the scheduler owner; they cannot be inferred from slot IDs or logical positions.

The SGF layout calculator is host-side arithmetic only. It does not allocate the planes, expose pointers, execute attention, or prove numerical equivalence.