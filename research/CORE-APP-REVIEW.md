# CoRE and APP: research review for SGF-RS

**Paper:** Chaofan Ling et al., *Coordinated KV Cache Residency and Adaptive Prefix Eviction for Agentic LLM Serving*, arXiv:2612.16206v1, 10 Dec 2026. [Abstract](https://arxiv.org/abs/2612.16206) · [HTML full text](https://arxiv.org/html/2612.16206v1) · [PDF](https://arxiv.org/pdf/2612.16206)

**Review status:** source-level research analysis. No paper code has been imported, no results have been reproduced, and no serving implementation is present in SGF-RS.

## Executive assessment

The paper addresses a different layer from SGF's semantic field. SGF compresses/approximates information represented by KV state; CoRE and APP manage the residency and eviction of exact, block-addressable KV state across multiple serving instances and memory tiers. These mechanisms are complementary, not interchangeable. SGF-RS should model them as a separate residency control plane and keep exact native KV blocks distinct from semantic summaries and orbital source records.

The optimization target is not raw cache size or per-instance hit rate. It is the expected cost of the longest reachable contiguous prefix under a global memory budget. A later block is not useful to a request when an earlier block in the same prefix is absent or inaccessible. For request blocks b1..bn, the reusable frontier is the largest h such that every block b1..bh is present in a location reachable by the selected instance. The paper's cost model charges peer/host transfer for reachable hits and recomputation for every block beyond that frontier.

## Workload insight

Agentic coding traffic has long, repeatedly submitted histories and comparatively short generated continuations. Tool outputs may be truncated, histories compacted, or sessions branched. Therefore, a session's next prompt is not guaranteed to be an append-only extension of its previous prompt. The paper reports a 142K-token median input and 444-token median output in the AgentX trace context; its own evaluation uses four coding-agent traces. These workload facts motivate optimizing prefix reuse and TTFT, not being treated as universal workload constants.

## CoRE: globally reachable logical blocks

CoRE combines three mechanisms:

1. **Global directory:** maps a stable block identity to every current physical location (local HBM, peer HBM, shared host). Instances query it to discover peer-resident prefixes. Consecutive peer blocks are coalesced into fewer transfers.
2. **Eviction-triggered demotion:** host memory acts as a victim tier. A unique inactive HBM block is written to host only when HBM evicts it, rather than being write-through mirrored after prefill. The HBM slot is not reused until the demotion write completes.
3. **Drop-after-load:** after a host block has been loaded into HBM and verified, the host copy is removed. If load/verification fails, retain the host copy; never delete the last valid copy.

A peer read intentionally may create a second HBM copy. This is an engineering trade-off: local future hits avoid another peer transfer, and asynchronous cross-instance deletion risks races. Both copies represent one logical block. On pressure, reclaim redundant copies first; only then demote or evict the last copy. The paper's ideal single-copy property applies to inactive blocks outside transfers, while temporary/intra-HBM duplicates can remain.

**Important design consequence:** do not implement a simplistic invariant that a logical block can have only one physical copy at all times. Track physical replicas, active pins and in-flight transfers separately from logical identity and deduplication accounting.

## APP: prefix-aware, rewrite-aware eviction

APP is deployed on the shared host pool in the paper because HBM pools belong to isolated engine processes. It combines private session groups for blocks first inserted by one session, a shared group for blocks reused by another session, an obsolete group for private suffix blocks beyond the LCP when that session's prompt is rewritten, per-session retention estimates over eight relative-position bins, a victim heap that considers the tail of each private group and the LRU candidate in the shared group, and three return-cost models selected online by shadow allocations.

On a returning session, compute the block-level longest common prefix (LCP) between its previous and new prompt. Private blocks after the LCP become obsolete and are preferred victims, but remain cached temporarily because an old branch may return. For surviving private blocks, estimate the fraction of each of eight relative-position bins retained by future prompts. The estimate uses an incremental update with step 1/sqrt(n) and a floor 1/(N_s+1) in the effective retention probability so a young session is not over-penalized by one rewrite. The highest-position private block is the natural tail victim because retention is non-increasing by position.

### Return-time portfolio

APP maintains online moments (mean and variance) of revisit gaps on both global request-index and wall-clock axes, per session and globally as fallback:

- **E0:** request-count axis; blends predicted periodic return distance and age/recency.
- **E1:** pure request recency baseline (1 + request_age) but still uses APP groups and retention estimates, so it is not ordinary block LRU.
- **E2:** wall-clock axis; same periodicity/recency blend in seconds.

The periodicity weight is kappa = mu^2 / (mu^2 + variance + epsilon^2). Return cost blends |mu - age| and age; regular sessions are kept near predicted return, irregular sessions degrade toward recency. APP runs three shadow allocation models, scores them from the contiguous-prefix blocks each would have retained on actual returns, and selects the model with the highest discounted, capacity-normalized feedback. This is online model selection, not a fixed global choice of E0/E1/E2.

## Results and their limits

The authors report CoRE mean-TTFT reductions of 29–38% on three long-context workloads with a host tier and 39–52% without one; session affinity plus CoRE yields further reductions on three workloads. APP alone reaches up to 34.4% lower mean TTFT on one host-tier workload and raises contiguous-prefix hit rate by 6.4 percentage points over LRU in simulation. These are paper-reported results for vLLM 0.30.0, Mooncake 0.3.14 and four coding traces on a four-Ascend-910B setup—not SGF-RS measurements and not expected gains on arbitrary hardware/workloads.

The evaluation also shows a critical caveat: when a workload is already near its reuse ceiling, directory lookup, peer transfer and eviction-time demotion can increase TTFT. CoRE+APP is not guaranteed to outperform CoRE alone; on some workloads the combined result is slightly worse. The scheduler/affinity policy and transfer topology matter.

## Integration boundary for SGF-RS

- CoRE/APP operate on exact, full KV blocks produced by a compatible model/runtime. SGF semantic wells are not interchangeable with these blocks and must not enter the exact block directory.
- The current sgf-store stores exact source records, not KV tensors; it is not a CoRE shared host tier.
- The current sgf-field is a synthetic vector-level approximation, not a serving cache.
- Implement the management algorithms first in a deterministic trace simulator using abstract block IDs and capacity units. Only after correctness, concurrency and workload validation should an adapter to vLLM/Mooncake or another engine be designed.
- Treat block identity as namespaced by tenant/security domain and full KV compatibility configuration: model weights/revision, tokenizer/chat template, block size, dtype and KV layout, attention/KV-head configuration, parallelism/rank mapping, RoPE/position semantics, multimodal content identity and runtime/kernel compatibility. Token equality alone is insufficient to guarantee byte-compatible KV.
- Never share across tenants by default. Cross-tenant deduplication can leak prompt membership/timing and may violate isolation expectations.

## Main risks and open questions

1. **Directory consistency:** stale entries, concurrent insert/evict, process restart, owner failure and in-flight transfers require generations/leases or another explicit fencing protocol.
2. **Last-copy safety:** demotion and drop-after-load must be ordered with durable completion/verification; no failed operation may make a block unreachable or delete the only valid copy.
3. **Prefix integrity:** block identity must be chained and prefix-closed; a missing interior block invalidates all later hits for that request.
4. **Rewrite semantics:** LCP must be calculated from canonical token/block identity, not prompt character length or session ID alone. Branch resurrection policy and obsolete retention need explicit bounds.
5. **Concurrency:** active blocks cannot be evicted; pin/refcount transitions and duplicate-first reclamation must be atomic relative to request admission and transfer completion.
6. **Model compatibility:** same token prefix under different weights, dtype, layouts, TP/PP mapping or position handling is not necessarily reusable KV.
7. **Security:** directory keys, trace metadata and timing can reveal sensitive prompt/session structure. Tenant-scoped namespaces and access control are mandatory.
8. **Operational trade-offs:** peer reads, directory RPCs, demotion writes and host lookups may cost more than recomputation for short/near-saturated workloads.
9. **APP overhead:** shadow allocation is O(M S log S) per request in the paper (M=8 bins, S sessions); benchmark large active-session counts and bound metadata.
10. **Failure/restart:** the paper's online algorithm needs a defined persistence/reset policy for directory and APP statistics; stale statistics must not compromise correctness.

## Recommended development sequence

A. Write down invariants and namespaced identity. B. Build a deterministic single-process multi-instance simulator. C. Implement CoRE's directory/reachable-frontier/duplicate-first/demotion/drop state machine with failure injection. D. Implement APP's groups, LCP rewrite invalidation, retention bins and E0/E1/E2 shadow selector. E. Replay real or legally distributable agent traces and compare against LRU, prefix-tail LRU, affinity-only, CoRE-only, APP-only and combined policies. F. Only then specify a runtime connector and execute a model-level serving experiment.

## Sources

- [Ling et al., arXiv:2612.16206v1](https://arxiv.org/abs/2612.16206)
- [vLLM MooncakeStoreConnector guide](https://docs.vllm.ai/en/stable/features/mooncake_store_connector_usage/)
- [Mooncake KV cache storage/sharing guide](https://github.com/kvcache-ai/Mooncake/blob/main/docs/source/deployment/integrations/vllm/kv-cache-storage.md)
- [vLLM KV offloading guide](https://docs.vllm.ai/en/latest/features/kv_offloading_usage/)


## Relationship to the wider LEONES KV portfolio

This review is one component of the cross-project map in [KV-RESEARCH-PORTFOLIO.md](../docs/KV-RESEARCH-PORTFOLIO.md). Keep CoRE/APP separate from the KVarN codec proposal, QSA read selection, SGF semantic field, and each engine's native page/checkpoint ownership. The portfolio links the dated LEONES source audits, master plan, simulator and runtime adapter dossiers.
