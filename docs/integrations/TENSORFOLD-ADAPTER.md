# TensorFold adapter dossier

**Status:** source-verified design plus a host-only read-only Vulkan pool projection in SGF-RS; no live TensorFold observer or Vulkan bridge.  
**Runtime:** [ashhart/TensorFold](https://github.com/ashhart/TensorFold).  
**LEONES context:** [TensorFold subproject record](https://github.com/robertosantosx2/LEONES/blob/main/docs/subprojects/TensorFold/README.md).

## 1. Source evidence and scope

The TensorFold source tree inspected for this dossier is main commit `1ce28b9630b8a76c5a218bcc0b10d3fe15d7537e`. LEONES also records the local TensorFold fork and its web/bridge work; the bridge is not the KV integration point. The adapter must target the **Engine internals**, not the browser API or the Python web bridge.

Relevant native files:

- `zig/src/core/prompt_radix.zig`: `Query` carries token key, prompt length, image identities, frame, salt, namespace and message starts. `Store` owns radix prefix matching, snapshots, limits, page/tail policies and optional disk tier.
- `zig/src/core/prompt_radix_evict.zig`: evicts eligible unpinned states, prefers superseded/moved conversation states and otherwise uses hit/use recency. A node with pins is not selected.
- `zig/src/core/kv_pool.zig`: one family-wide pool, per-stream leases, logical pages, layout/accounting and page ownership.
- `zig/src/core/kv_reclaim.zig`: ordered reclaim chain, currently bounded to four stores.
- `zig/src/core/kv_tier.zig`: host canonical pages and device frames; leases, pins, dirty state, generation tickets and frame validity.
- `zig/src/core/shared_kv.zig`: shared prompt prefix plus round-major lane blocks; K is already RoPE-rotated and V is unchanged.
- `engines/vulkan_tf/src/paged_kv.zig`: Vulkan sparse virtual K/V buffers backed by ref-counted physical device pages; this implementation declares 256 tokens per page.

The 256-token Vulkan page constant is not a universal TensorFold page size. The core pool layout carries family-specific `page_tokens`; an adapter must query the live layout and never hardcode the Vulkan value for other engines/families.

## 2. Correct integration point

SGF should integrate at the boundary between the native prompt radix store, family KV pool and tier manager:

1. Observe the fully canonical prompt identity before `Store.begin`.
2. Ask the native radix store for the exact reusable prefix and resume plan.
3. Observe which logical pages and physical frames are actually retained/reachable.
4. Feed session return/rewrite events to APP.
5. When memory pressure occurs, ask APP/CoRE for a logical candidate, then let TensorFold's own eviction/reclaim path decide whether a page/state can be released.
6. Report the completed reclaim and updated generation/location state back to SGF.

Do not insert an independent SGF allocation layer between the engine and its existing `kv_pool.Pool`. That would duplicate reference counts and create two competing owners.

## 3. Identity mapping

Map the SGF compatibility manifest to TensorFold's native `prompt_radix.Query` fields:

| SGF identity component | TensorFold field / validation |
|---|---|
| Canonical token prefix | `Query.key`, `prompt_len` |
| Multimodal payload identity | `Query.images` (`Identity` includes position, rows, patch grid and content hash) |
| Frame/position context | `Query.frame` |
| Per-request salt | `Query.salt` |
| Model/runtime namespace | `Query.namespace` plus engine/model compatibility manifest |
| Message-boundary hints | `starts`, `message_starts` |

A token-only digest is insufficient for image prompts or different frames. Salt and namespace must be deterministic across processes only when the underlying model, tokenizer, image processing and runtime ABI are identical.

TensorFold's prefix tree returns the longest resumable prefix under its page/chunk rules. SGF must not invent a deeper resume point than the engine can safely restore. The native store also handles checkpoint tails and disk restoration; SGF should consume its reported result rather than maintaining a second tree of physical checkpoints.

## 4. Residency and transfer mapping

TensorFold's host tier distinguishes logical page ownership from device-frame residency:

- Host pages are canonical backing rows.
- Device frames are replaceable residents of those pages.
- A `Ticket` identifies a frame and generation.
- `valid(id, ticket)` checks that the frame still maps the same page at the same generation.
- `pin`/ `fill` reserve frame use for a lease; pins must be released after device work completes.
- Dirty pages cannot be reclaimed until synchronized to host.
- A failed batch fill rolls back newly mapped misses rather than leaving a false resident mapping.

This is already close to the safety model SGF needs. The adapter should translate tickets and pool ownership into SGF observation handles, not reimplement a second generation counter or host copy protocol.

Required state transitions:

`HostCanonical -> FrameReserved -> CopyInFlight -> FrameVerified -> PinnedForExecution -> Unpinned`

For demotion:

`DirtyFrame -> HostSyncInFlight -> HostVerified -> FrameUnmapped -> GenerationAdvanced`

A failed copy/sync leaves the authoritative source intact. Stale tickets are misses. SGF cannot declare a transfer committed until TensorFold reports the new ticket valid.

## 5. CoRE/APP policy mapping

- CoRE duplicate detection maps to multiple engine-reported frame/page locations for the same exact logical page. Reclaim a redundant frame only when TensorFold confirms another reachable canonical/resident copy remains.
- Host is not an optional mirror created by SGF; it is the tier's canonical page backing. SGF must not implement paper-style host drop-after-load against TensorFold's canonical host store.
- APP observes session prompt rewrites and ranks only inactive snapshots/pages that TensorFold marks reclaimable.
- Existing native radix eviction already protects pinned nodes and prioritizes superseded conversation state. APP should complement that policy, not override its pin and ancestry rules.
- Disk snapshots and host canonical pages are different storage semantics. Do not merge them into one generic "host cache" category.

## 6. Required adapter capability declaration

Initial TensorFold adapter capabilities should be conservative:

- exact prefix lookup: supported by native radix store;
- multimodal identity: supported by native query identity;
- checkpoint/snapshot retention: supported by native store;
- page/lease ownership: supported by native KV pool;
- host/device frame tickets and pinning: supported by native tier;
- engine-confirmed eviction: supported by native reclaim path;
- SGF-managed physical tensor transfer: **unsupported**;
- cross-engine KV restore: **unsupported**;
- independent external directory authority: **unsupported until a stable engine hook exists**.

## 7. Tests required before enabling the adapter

1. Token-only and image-bearing prompts with matching/differing frame, salt and namespace.
2. Longest-prefix result at page edge, chunk edge and checkpoint-tail edge.
3. Prefix branch divergence inside a compressed radix edge.
4. Pinned node and pinned frame survive every SGF candidate ranking.
5. Dirty host/device state cannot be unmapped before successful sync.
6. Frame reuse increments generation; stale tickets cannot validate.
7. Failed host/device copy retains a valid authoritative source.
8. Shared page references remain valid when one session is released.
9. Model-family page geometry is read from the runtime, including non-256-token layouts.
10. Fresh-prefill versus restored-prefix logits/KV differential.

## 8. Integration stages

- **T0 — source hook proposal:** identify the narrowest stable API around `prompt_radix.Store`, `kv_pool.Pool` and `kv_tier.Tier`; request maintainer review before changing upstream.
- **T1 — observer-only adapter:** emit prompt/session/residency/pin/reclaim events; no policy-driven eviction.
- **T2 — APP advisory mode:** rank eligible inactive candidates and compare with native eviction without applying decisions.
- **T3 — CoRE coordination:** only after a stable shared directory API exists; native pool remains physical owner.
- **T4 — opt-in control:** apply selected reclaim candidates through native APIs and pass all safety/differential gates.

No T-stage has been run. TensorFold's web UI/bridge, OpenAI-compatible chat endpoint and PWA are not substitutes for these engine hooks.

## 9. Target-fork readiness: LEONES fork versus upstream

A second tree inspection compared the fork referenced by the LEONES TensorFold baseline with official upstream:

- LEONES fork `robertosantosx2/TensorFold` main: `57ba475a5033ece4190a916aa4595a5a6086538d`.
- Official upstream `ashhart/TensorFold` main: `1ce28b9630b8a76c5a218bcc0b10d3fe15d7537e`.

The fork contains `zig/src/core/prompt_radix.zig` and `zig/src/core/kv_pool.zig`, but its inspected main tree does **not** contain `zig/src/core/kv_tier.zig` or `engines/vulkan_tf/src/paged_kv.zig`. Those files are present in the inspected official upstream tree.

This is a material integration distinction: the source-level host/device generation-ticket and Vulkan sparse-page mapping described above is verified against official upstream, not against the current LEONES fork main. Before coding against the fork, either:

1. choose official upstream as the adapter target and submit/coordinate any hook upstream; or
2. reconcile/sync the fork and re-verify the exact commit and its host/device tier implementation.

Until that choice is made, the TensorFold adapter remains observer-design only. Do not write code that imports the missing fork paths or assume the fork's KV-tier lifecycle matches upstream.
