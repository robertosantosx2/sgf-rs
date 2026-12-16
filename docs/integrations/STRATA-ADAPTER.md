# Strata adapter dossier

**Status:** source-verified design plus a metadata-only checkpoint/stage observation model in SGF-RS; no native Strata producer, FFI or runtime hook.  
**Runtime:** [alesha-pro/Strata](https://github.com/alesha-pro/Strata).  
**LEONES evidence:** [Strata subproject](https://github.com/robertosantosx2/LEONES/blob/main/docs/subprojects/Strata/README.md) and [Qwen4-35B-A3B MSI record](https://github.com/robertosantosx2/LEONES/blob/main/docs/subprojects/Strata/QWEN4-35B-A3B-GSQ-RCO-IQ3-XXS-MSI-2026-12-08.md).

## 1. Source evidence and scope

The LEONES Qwen4 campaign pins Strata commit `6328e2f1e9a0a959a34080ea510818c6107efbd3`. The current source was inspected at that commit for `engine/include/strata/core/conversation_cache.hpp` and `docs/PROMPT_CACHE_TAIL.md`. The adapter must be rebased and re-reviewed against the exact Strata commit selected for each future campaign.

Relevant native structures and policies:

- `ConversationCheckpoint`: token IDs, image identities, GDN/PLE/tail/dead/block-position state, LRU usage, a runtime-only shared-prefix `pinned` mark, optional prompt plan and per-stage checkpoint parts.
- `ConversationKv`: per-layer K/V, scale and pooled buffers plus format, cells, heads, head dimension, page size and indexer metadata. A device tag and pending asynchronous copy lifetime are tracked.
- `ConversationKvReuse`: saved per-layer KV, original captured token extent, earliest unchanged token extent, stage-specific state and source conversation IDs. Loop execution mode has an additional compatibility key when enabled.
- `ConversationCache`: owns parked conversation images and their reuse lifetime; token equality, image identity and steering mode are required for reuse.

The engine's existing prompt cache is checkpoint-oriented, not a generic global page allocator. Its tail and message-boundary policies are bounded and opt-in.

## 2. Correct integration point

SGF should observe Strata's conversation cache and checkpoint decisions at the native serve lifecycle:

1. Observe the canonical prompt token IDs, image identities and steering/execution mode.
2. Receive the native exact-match and unchanged-prefix result.
3. Observe per-layer KV metadata and the captured/unchanged token extents.
4. Report session return intervals and rewrites to APP.
5. Rank only parked, unpinned, inactive checkpoint/reuse images that Strata declares eligible.
6. Let Strata's cache manager release the checkpoint and its associated per-layer resources atomically.

Do not attempt to turn every Strata `ConversationKv` into TensorFold-style independently addressable pages. Strata's checkpoint and stage ownership rules must remain intact.

## 3. Identity and fidelity requirements

The SGF compatibility manifest must include:

- exact model/checkpoint digest, tokenizer and chat-template identity;
- token IDs and `ConversationImageKey` values (start plus image hash);
- steering mode and optional loop-adapter key;
- layer count and per-layer attention/recurrent kind;
- KV format, cells, heads, head dimension, page size, K/V scale format and pooled/indexer layout;
- RoPE and position semantics, context/attention mode and sliding-window behavior;
- layer-split topology and stage identity;
- runtime commit/build and device backend;
- tenant/session isolation namespace.

The saved `captured_tokens` and `unchanged_tokens` fields are important: a parked KV image may only be reused through the prefix that is still unchanged. The adapter must not promote the old captured extent to the new prompt length.

## 4. Pins, stage splits and asynchronous copies

Three native lifetime rules are non-negotiable:

1. A shared-prefix checkpoint marked `pinned` is read-only state from which suffixes branch; it must not be selected as an APP victim.
2. Layer-split checkpoints may own one state part per stage. Evicting only one stage would leave an incomplete, unusable checkpoint; selection and release must be atomic across all parts.
3. `ConversationKv::pending` represents an asynchronous copy lifetime. A candidate is not physically reclaimable until the copy completes and the native owner releases it.

The whole-session parking implementation is documented as single-GPU and rejects stage parts. Ordinary layer-split checkpoints retain per-stage running state. The adapter must query the actual mode and refuse unsupported combinations.

## 5. CoRE and APP mapping

- CoRE logical identity maps to a Strata conversation prefix plus model/runtime/layer manifest. The same prefix can have several checkpoint images, but those images are not assumed byte-identical across device tags or execution modes.
- CoRE should observe native per-layer storage and checkpoint ownership; it must not introduce a second physical directory for opaque `ConversationBuffer` allocations.
- APP's obsolete suffix maps to the portion beyond the native LCP/unchanged extent. Only inactive parked suffix state may be ranked.
- Existing Strata checkpoint LRU and `--prompt-cache-tail` policy remain the fallback. The tail checkpoint is explicitly bounded and evicted first; APP must not silently turn it into an unbounded history.
- `STRATA_CACHE_MESSAGE_BOUNDARY` is opt-in and has documented minimum-prefix/tail constraints. The adapter should observe its result rather than toggle environment variables or alter chunk geometry.

## 6. LEONES validation boundary

LEONES records a physical Qwen4-35B-A3B run on the MSI with Strata commit `6328e2f1e9a0a959a34080ea510818c6107efbd3`, prompt length 49, context 512, and a 320-token generation. It reports 15.47 tok/s prefill and 6.34 tok/s decode for that one run. The report also records a stop-token/turn-termination issue and zero accepted speculative drafts in that configuration.

Those figures are not SGF integration results. They are evidence that Strata's existing hybrid expert/host/GPU path runs on the reference machine, not evidence that an external KV coordinator can safely control it.

## 7. Tests required before enabling the adapter

1. Identical IDs/images/steering mode reuse the same native prefix; each mismatch misses.
2. Rewritten final user message restores only through `unchanged_tokens`.
3. Pinned shared-prefix checkpoint cannot be selected.
4. Stage-split checkpoint candidate is selected/released as one atomic group.
5. Pending asynchronous copy blocks physical reclamation.
6. Device-tag mismatch falls back to authoritative host buffers/native restore.
7. Loop mode mismatch rejects reuse.
8. Native prompt-tail and message-boundary checkpoint behavior remains unchanged in observer-only mode.
9. Fresh prefill and resumed checkpoint produce equivalent logits/KV at the first resumed step.
10. Cancellation, process restart and memory-pressure eviction do not leave partial checkpoint state.

## 8. Integration stages

- **S0 — source pin and hook review:** pin the exact runtime commit and obtain maintainer review of a read-only event hook.
- **S1 — observer-only adapter:** capture prompt, LCP, checkpoint, per-layer KV and pin events.
- **S2 — APP advisory mode:** compare APP victim ranking with Strata's native LRU without changing eviction.
- **S3 — CoRE directory observation:** report logical prefix to native checkpoint/image locations; no external tensor copies.
- **S4 — opt-in native eviction request:** only when Strata exposes an atomic checkpoint release API and all lifetime/differential tests pass.

S0 source pinning is refreshed to Strata's `integration/upstream-main-20261216` base (`51c71e19`). The SGF-RS model copies checkpoint, per-layer K/V metadata, pinned shared-prefix state, unchanged-prefix extent, pending-copy state and atomic stage grouping. It does not expose physical `ConversationBuffer` locations, release checkpoints, or modify Strata. S1 native event production and later stages remain unimplemented. Do not infer runtime compatibility from the single Qwen4 smoke campaign.
