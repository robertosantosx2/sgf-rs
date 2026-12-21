# SGF runtime integration architecture

**Status:** implementation contract and integration plan; no engine adapter is implemented by this document.  
**Targets:** TensorFold, Strata and LLM.asm.  
**Explicitly out of scope:** vLLM, Mooncake and generic serving frameworks.

## 1. Design decision

SGF-RS is the **policy and coordination plane**, not a replacement allocator and not the owner of runtime KV tensors.

Each target engine already has a distinct cache representation and lifecycle:

- TensorFold: logical pages, reference-counted device pages, radix prompt snapshots and a host/device tier.
- Strata: conversation checkpoints and per-layer K/V reuse images, with prompt identity and execution-mode constraints.
- LLM.asm: fixed native arena, 16-token physical pages, slot references and a radix prefix cache.

A common SGF policy must not flatten these mechanisms into one assumed physical page format. The adapter translates engine events and capabilities into the common policy model; the engine remains authoritative for allocation, tensor ownership, synchronization and physical reclamation.

**No cross-engine KV tensor reuse is enabled.** A logical prefix may be recognized by more than one adapter only as metadata. Tensor bytes are reusable only inside a runtime that explicitly proves representation compatibility and offers a safe restore operation.

## 2. Separation of responsibilities

| Concern | SGF-RS | Runtime adapter | Engine |
|---|---|---|---|
| Exact logical block identity | Defines manifest and digest contract | Builds it from engine/model metadata | Supplies authoritative model/runtime facts |
| CoRE residency policy | Chooses logical residency/reclaim priorities | Maps candidates and events | Owns buffers, pages, copies and synchronization |
| APP rewrite policy | Detects LCP/rewrite and ranks eligible candidates | Reports session/prompt events and eligibility | Confirms pins, active use and actual evictability |
| Prefix lookup | Defines prefix-closed semantics | Calls engine-native lookup | Performs exact token/image/KV match |
| Transfer and promotion | Defines state transitions and safety rules | Requests engine operations | Executes copies, validates completion and owns rollback |
| Metrics | Defines common counters and event schema | Normalizes available counters | Emits measured timing and memory data |

The adapter must never free or overwrite a buffer merely because SGF selected a logical victim. A victim is a request to the engine to reclaim an eligible representation.

## 3. Compatibility identity

A token sequence alone is not a KV identity. Every reusable prefix must be scoped by a versioned compatibility manifest containing, where applicable:

- engine family, runtime ABI version and runtime build/commit;
- model architecture, immutable weight/checkpoint digest and model configuration;
- tokenizer vocabulary/merge digest and chat-template/system-prompt identity;
- model revision, adapters/LoRA and execution mode;
- layer map, including hybrid attention/recurrent layers;
- query-head/KV-head geometry, head dimension, GQA/MQA grouping;
- K/V dtype, quantization metadata, physical layout, strides and page/block geometry;
- RoPE variant, scaling parameters, position origin and partial-rotary semantics;
- causal mask, sliding-window and attention implementation;
- multimodal identity (image/audio/video payload hashes, frame/patch geometry and ordering);
- device/backend, parallel topology and runtime-specific KV ABI;
- tenant/security namespace and process/arena generation.

The canonical prefix digest is chained over the compatibility-manifest digest, parent-prefix digest and canonical block contents. Use a collision-resistant digest in production. The current `sgf-cache` caller-supplied `u64` identity is a prototype handle, **not** a production digest implementation.

Unknown, missing or conflicting fields mean **cache miss**. Do not silently coerce formats or use a digest hit as proof that a tensor is valid.

## 4. Common adapter lifecycle

The minimum event vocabulary is:

1. `RuntimeStarted`: runtime identity, ABI, model manifest and arena/process generation.
2. `SessionOpened`: stable session key and isolation namespace.
3. `PromptObserved`: canonical block identities in prompt order, request index and monotonic timestamp.
4. `PrefixLookup`: ask the engine for its longest exact, causally resumable prefix.
5. `ResidencyObserved`: logical block plus engine-owned physical locations and generation tickets.
6. `PinAcquired` / `PinReleased`: active execution or transfer lifetime.
7. `TransferStarted` / `TransferCommitted` / `TransferFailed`: source and destination generations.
8. `PromptRewritten`: previous/new prompt LCP and session state.
9. `EvictionProposed` / `EvictionCommitted`: policy proposal versus engine-confirmed physical reclaim.
10. `SessionClosed` / `RuntimeStopped`: release ownership and invalidate all process-scoped handles.

The engine must confirm successful destination publication before a source is released. Stale transfer completions must not restore old generations. If directory or adapter state is unavailable, the safe behavior is a miss/recompute, not speculative tensor reuse.

## 5. CoRE and APP composition

CoRE answers **where an exact block is reachable** and how duplicate physical replicas should be reclaimed. APP answers **which inactive prefix should lose retention** after considering session rewrites and return intervals.

They must be composed without giving APP authority over active engine allocations:

- APP ranks only engine-confirmed eligible candidates.
- A pinned, active, in-flight, dirty or sole-required replica is not an eligible victim.
- Obsolete suffixes are first-choice victims only when the runtime confirms they are not still shared or pinned.
- CoRE duplicate reclamation may remove a redundant physical replica without deleting the logical prefix.
- Removing the final reachable copy requires an explicit policy decision and engine acknowledgement.
- APP's shadow models evaluate policy outcomes; they never create three physical caches.

## 6. Capability negotiation

Adapters expose typed capabilities rather than assuming every engine implements every operation:

- exact prefix lookup and publish;
- prefix clone/adopt and truncate;
- per-block/page pinning;
- duplicate replica discovery;
- host/device demotion and promotion;
- generation/fencing checks;
- active-session and in-flight-work visibility;
- checkpoint or KV restoration;
- hybrid-layer/recurrent-state support;
- image/multimodal identity;
- cancellation and rollback.

A missing capability disables only the dependent optimization. It must not be emulated by copying opaque tensor bytes or bypassing the engine's allocator.

## 7. Correctness gates before any performance claim

For each engine/model configuration:

1. Capture the native baseline with caching disabled or in its existing default mode.
2. Verify manifest mismatch causes a miss (model, tokenizer, template, RoPE, dtype, layout, tenant, backend).
3. Verify identical prefixes reuse the engine-native state.
4. Verify one-token divergence and interior misses produce a prefix-closed frontier.
5. Verify rewrites preserve only the valid leading prefix and do not resurrect stale suffixes.
6. Exercise cancellation, slot reuse, process restart, transfer failure and stale completion.
7. Prove pins prevent reclamation and a last required copy cannot disappear.
8. Compare restored KV bytes or engine-native numerical outputs with a fresh prefill.
9. Compare attention outputs/logits against the engine's native path under a predeclared tolerance.
10. Only then measure TTFT, prefill, memory, throughput and p50/p95 under paired workloads.

CI for SGF-RS validates the Rust policy and fixtures. It does not validate any of the three native engines. Native integration requires separate engine-side CI and target-runtime evidence.

## 8. CoRE physical-eviction adapter boundary

The correlated APP-to-CoRE eviction event contract is specified separately in [CoRE engine-adapter boundary](CORE-ENGINE-ADAPTER-CONTRACT.md). It defines the required proposal, atomic native revalidation/reclaim, authoritative confirmation, retry and conformance-test semantics. It remains a design contract: no production engine adapter, process transport or allocator integration is implemented by that document.


## 9. Selected concrete engine: TensorFold Vulkan

The first engine target is upstream [ashhart/TensorFold](https://github.com/ashhart/TensorFold), specifically its Vulkan paged-KV path. See [the pinned source audit and staged adapter plan](TENSORFOLD-VULKAN-ADAPTER-AUDIT.md). The first implementation gate is read-only page lifecycle instrumentation owned by TensorFold; SGF must not call the private pool allocator or claim physical eviction through the current C ABI.

## 10. Implementation sequence

1. Freeze this engine-neutral contract and the three adapter maps.
2. Add a versioned compatibility manifest and canonical digest implementation in SGF-RS.
3. Build a single event-driven simulator that composes directory, tiering and APP (the existing simulators are currently separate).
4. Implement one adapter at a time behind an opt-in feature/ABI, starting with the runtime whose maintainers expose the safest hooks.
5. Add engine-side tests and differential KV restoration.
6. Run physical validation only after source-level and CI gates pass.

## 11. Verified source map

The following source trees were inspected through GitHub. Paths identify the native mechanisms; they are not claims that an SGF hook already exists.

- TensorFold: `ashhart/TensorFold`, main at `1ce28b9630b8a76c5a218bcc0b10d3fe15d7537e`; see `zig/src/core/prompt_radix.zig`, `prompt_radix_evict.zig`, `kv_pool.zig`, `kv_tier.zig`, `shared_kv.zig`, `engines/vulkan_tf/src/paged_kv.zig`.
- Strata: `alesha-pro/Strata`; LEONES MSI evidence pins `6328e2f1e9a0a959a34080ea510818c6107efbd3`; see `engine/include/strata/core/conversation_cache.hpp`, `engine/include/strata/core/ink_kv_grow.hpp`, `docs/PROMPT_CACHE_TAIL.md`, `docs/MESSAGE_BOUNDARY_CACHE.md`.
- LLM.asm: `alesha-pro/llm.asm`, main at `80a76a9ee98e80dba5aaa426b2b756d37f1a7ec5`; see `00-engine/runtime/scheduler/README.md`, `scheduler_abi.inc`, `radix.inc`, `shared/transformer.asm`.

LEONES source-of-truth records: [TensorFold subproject](https://github.com/robertosantosx2/LEONES/blob/main/docs/subprojects/TensorFold/README.md), [Strata subproject](https://github.com/robertosantosx2/LEONES/blob/main/docs/subprojects/Strata/README.md), [Qwen4 Strata MSI record](https://github.com/robertosantosx2/LEONES/blob/main/docs/subprojects/Strata/QWEN4-35B-A3B-GSQ-RCO-IQ3-XXS-MSI-2026-12-08.md), [LLM.asm context record](https://github.com/robertosantosx2/LEONES/blob/main/docs/benchmarks/llm-asm-qwen3-0.6b-context-2026-11-25.md), and [LLM.asm AVX-VNNI artifact manifest](https://github.com/robertosantosx2/LEONES/blob/main/research/experiments/qwen3-batched-prefill-avx-vnni-integration-20261203/ARTIFACT-MANIFEST.md).

## 12. Explicit non-claims

No TensorFold, Strata or LLM.asm adapter has been implemented or executed by this change. No engine repository was modified. No GPU, model, MSI, TTFT or cross-runtime KV compatibility result is claimed.


## Research and fidelity references

Read [Semantic Memory and Exact KV: Contracts and Ownership Boundaries](SEMANTIC-AND-EXACT-KV-BOUNDARIES.md) before adding an adapter or lifecycle operation. The broader [LEONES KV research portfolio](KV-RESEARCH-PORTFOLIO.md) records how SGF, CoRE/APP, KVarN, QSA and the three engine-specific cache models relate. The primary SGF paper and its evidence attribution are documented in [Research Foundations and Attribution](RESEARCH-FOUNDATIONS-AND-ATTRIBUTION.md).
