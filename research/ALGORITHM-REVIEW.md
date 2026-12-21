# SGF Algorithm Review: Mathematical Hypotheses and Implementation Audit

**Status:** independent design analysis; not a reproduction of the complete reference algorithm.
**Reviewed:** 2026-12-21.
**Primary reference:** Curtis Siemens, [arXiv:2612.17084](https://arxiv.org/abs/2612.17084).
**Related exact-KV work:** Chaofan Ling et al., [arXiv:2612.16206](https://arxiv.org/abs/2612.16206).
**Engineering reference:** [data2json/sgf](https://github.com/data2json/sgf), a separate clean-room implementation.

## 1. Problem statement and scope

During autoregressive inference, a conventional transformer KV cache stores keys and values for retained token positions across attention layers. For a dense decoder, a first-order estimate is:

$$
B_{KV} \approx 2 \cdot L \cdot T \cdot H_{kv} \cdot D_h \cdot b
$$

where L is the number of layers, T is the number of retained tokens, H_kv is the number of KV heads, D_h is the head dimension, and b is bytes per element. This estimate excludes alignment, allocator overhead, page metadata, scratch buffers, temporary copies, replicated blocks and non-attention recurrent state.

Siemens's SGF proposal aims to bound the resident historical representation while preserving exact details separately for retrieval. This is not equivalent to a sliding window: older history is represented in semantic structures rather than simply discarded. The paper's "unmodified model" claim concerns model weights; it does not mean that attention state construction, position mapping, or runtime integration are unchanged.

SGF-RS is an independent Rust research implementation of selected data structures and hypotheses. It is not a production inference runtime and does not yet extract or restore native model K/V.

## 2. Resident field: data model and mathematical approximation

### 2.1 Exact recent window and semantic wells

The conceptual resident state distinguishes:

- **Recent exact window:** recent observations retained without semantic compression.
- **Wells/centroids:** bounded slots representing groups of older observations.
- **Mass:** represented token count or effective multiplicity.
- **Representative position:** a position used when the well is presented to attention.
- **Dispersion:** statistics describing information lost by aggregation.
- **Provenance:** references to the original source records and token ranges.

A well is not just a vector. A model-facing implementation would need a versioned per-layer/per-head layout, key and value representation, mass, position, source lineage, fidelity, dispersion and algorithm version. SGF-RS currently uses a vector-level prototype; it does not implement the complete model-facing layout.

### 2.2 Weighted centroids and log-mass correction

For a group C_i containing m_i keys and values, a natural weighted centroid is:

$$
\mu_i = \frac{1}{m_i}\sum_{j\in C_i} k_j,
\qquad
\nu_i = \frac{1}{m_i}\sum_{j\in C_i} v_j
$$

A representative attention logit can include multiplicity:

$$
s_i(q) = q^T\mu_i + \ln(m_i)
$$

and a corresponding normalized output:

$$
\operatorname{Attn}_{SGF}(q) =
\frac{\sum_i e^{s_i(q)}\nu_i}
{\sum_i e^{s_i(q)}}
$$

The log-mass term is exactly equivalent to summing repeated identical-key contributions when every key in the group is identical. With heterogeneous keys, the centroid does not preserve the original set of logits. The correction does not reconstruct the lost key distribution and does not guarantee equivalent attention.

**Implementation consequence:** measure intra-well dispersion and compare candidate attention against a full-KV reference. A low centroid distance alone is not a sufficient merge criterion.

### 2.3 Merge cost: published facts versus independent hypotheses

The paper describes weighted aggregation and merging but does not publish every implementation detail or a complete parameterized merge-cost formula. SGF-RS must not invent one and attribute it to Siemens.

Independent candidate cost terms include:

- normalized key-centroid distance;
- value-centroid distance;
- within-well key and value dispersion;
- representative-position gap and ordering constraints;
- mass imbalance;
- layer/head-specific activation similarity under calibration queries;
- measured attention/output error on a replay corpus.

The current SGF-RS merge-cost weights are engineering hypotheses. They are configurable and deterministic, but that does not make them paper parameters. Any future change must include ablations and report worst-case as well as mean error.

## 3. RoPE and bounded position frames

### 3.1 Why pre-RoPE representation matters

In RoPE-based models, key vectors are rotated according to token position. Averaging already-rotated keys from different positions mixes vectors expressed in different positional frames. A design that aggregates pre-RoPE keys and rotates the representative at read time avoids that particular phase-mixing error.

This is still not a complete solution. The runtime must define the exact RoPE variant, rotary dimensions, scaling, position origin, partial-rotary behavior, and query/key transformations for each model family. Values usually do not receive the same RoPE rotation, but this must be verified for the target architecture.

### 3.2 Bounded positions are a transformation, not free extrapolation

Mapping a very long history into a bounded read frame may keep presented positions within the model's trained range. It does not mean the model was trained on the compressed history or that original relative distances remain unchanged.

A correct design must define:
- monotonic ordering of representative positions;
- collision handling and spacing;
- exact adjacency of the recent window to the current query;
- separation between anchor, historical wells, bridge and recent window;
- behavior when the frame is full and additional merges occur;
- causal masks and interaction between recalled material and wells;
- model-specific RoPE scaling and hybrid-attention semantics.

Tests must include ordering, recency, repeated facts, temporal relations and multi-hop tasks, not only needle retrieval.

**SGF-RS status:** RoPE transformation, bounded position mapping and causal-mask integration are not implemented.

## 4. Orbital Memory: exact source persistence

### 4.1 Surprisal is not the same as future importance

A common surprisal expression is:

$$
I_t = -\log p(x_t\mid x_{<t})
$$

Surprisal can identify unexpected material, but unexpected does not mean useful later. A low-surprisal identifier, date or explicit user fact may be important; a surprising phrase may never matter again.

An independent write policy may evaluate:
- surprisal and novelty;
- named entities, dates, quantities and identifiers;
- explicit facts and durable preferences;
- provenance and confidence;
- sensitivity/privacy signals;
- storage budget, duplication and retention cost.

The current SGF-RS write gate receives caller-supplied signals. It is not a model-derived surprisal extractor or a privacy classifier.

### 4.2 Record contract

A production-oriented source record should identify:
- stable record/session identity and token range;
- exact source bytes or token IDs, subject to privacy policy;
- tokenizer and model revision where relevant;
- causal order and timestamps;
- source checksum and schema version;
- write-gate signals and decision reason;
- provenance, retention and deletion state;
- any tensor payload as a separate typed object with model/runtime geometry.

The current append-only store has versioned framing and an accidental-corruption checksum. It does not provide authenticated integrity, encryption, deletion, compaction, multi-process writer coordination or complete crash recovery. It must not be used as a production sensitive-data store.

## 5. Orbital Recall and exact KV rehydration

### 5.1 Three different operations

Do not conflate:

1. retrieving original text/token IDs from persistent storage;
2. recomputing K/V from those tokens;
3. restoring the same K/V tensors generated in their original causal context.

The first can be exact if the source record is intact. The second does not automatically reproduce the third: hidden states and K/V for a segment depend on its preceding causal context and model configuration. Re-prefilling an isolated fragment may produce different K/V.

Exact restoration requires either preserving the original K/V tensors with their complete layout and positional semantics, or preserving enough causal state to reproduce the original prefill exactly. A runtime adapter must validate layer/head geometry, GQA/MQA grouping, dtype/quantization, strides, RoPE, position, causal extent and model/runtime identity.

A centroid or text record is not an exact KV snapshot.

### 5.2 Recall quality is a separate research problem

The paper does not disclose every detail of the recall scoring implementation. An independent scorer must be evaluated using:
- recall@k and precision@k;
- false-positive and ambiguous-entity rates;
- latency p50/p95 and bytes read;
- recall budget and rehydration cost;
- duplicate, contradictory and superseded facts;
- downstream answer quality and source attribution.

Lexical overlap is a baseline, not semantic retrieval. The current SGF-RS recall implementation is explicitly lexical.

### 5.3 Runtime insertion contract

Reintroducing K/V into attention must preserve:
- tensor layout and strides;
- causal position and mask;
- RoPE transformation;
- GQA/MQA mapping;
- quantization scales and metadata;
- stream ordering, page-table publication and buffer lifetime;
- graph-capture constraints and scratch-buffer ownership.

A system that compiles and generates text has not thereby demonstrated correct causal restoration.

## 6. Related KV research: complementary mechanisms

The LEONES portfolio contains distinct lines:

- **CoRE:** coordinates logical exact-block identity and physical residency across instances/tiers.
- **APP:** detects prefix rewrites and ranks inactive exact-block candidates.
- **KVarN:** compresses the stored K/V representation.
- **QSA and sparse attention:** reduce the set of KV entries read for attention; they do not necessarily reduce the allocated KV footprint.
- **Paged/radix caches:** manage block allocation, prefix reuse, references and copy-on-write.
- **Tiering/persistence:** move or preserve native state across HBM, host and storage.
- **SGF:** maintains an approximate bounded semantic representation plus separate exact source records and recall.

These mechanisms can be composed only through explicit compatibility and ownership contracts. They must not be collapsed into a single "KV compression" feature.

See [KV-RESEARCH-PORTFOLIO.md](../docs/KV-RESEARCH-PORTFOLIO.md) for the LEONES inventory and dated source records.

## 7. Engine integration principles

SGF-RS is a policy/control-plane prototype. The engine owns native K/V tensors, page tables, physical buffers, pins, synchronization and reclamation.

- **TensorFold:** observe its prompt radix store, family KV pool, leases, page tickets and tier manager. The SGF adapter is currently a host-side read-only projection, not a live Vulkan observer.
- **Strata:** observe conversation checkpoints, per-layer K/V metadata, unchanged-prefix extents, stage ownership and pending-copy state. The SGF adapter is metadata-only; it does not release native checkpoint resources.
- **llm.asm:** observe scheduler work rows, slot versions and native page/prefix outcomes. The SGF adapter is pointer-free and has no NASM producer, FFI or executor hook.

A common policy must not invent a universal page size. TensorFold family pages, Strata QSA pages, KVarN canonical tiles and llm.asm scheduler pages have different geometry and ownership semantics.

## 8. Required validation ladder

1. **Mathematical reference:** compare semantic attention with full attention over deterministic synthetic inputs.
2. **Numerical robustness:** finite values, extreme magnitudes, mass overflow, dimensions, dispersion and deterministic merges.
3. **Storage correctness:** truncation, corruption, partial writes, reopen and failure rollback.
4. **APP correctness:** prompt LCP rewrites, obsolete suffixes, shared blocks, active pins and deterministic portfolio updates.
5. **CoRE correctness:** multiple replicas, generation fencing, source pins, failed transfer, last-copy protection and reconciliation.
6. **Simulator validity:** paired traces, prefix-closed hits, policy ablations and explicit cost-unit semantics.
7. **Native observer:** engine-owned lifecycle events, stable generations and bounded telemetry; no tensor ownership transfer.
8. **Runtime restore:** differential tests against the native engine, including causal and positional correctness.
9. **Model quality:** held-out long-context and conversation benchmarks with fixed model, tokenizer, prompts, seeds and scoring.
10. **Performance:** measured memory by tier, TTFT, prefill/decode, transfer overhead and CPU/GPU utilization.

No stage may be inferred from another. In particular, a passing Rust build or simulator is not hardware, model-quality, or serving evidence.

## 9. Review conclusion

SGF-RS currently contains useful, independently testable foundations: bounded exact-source storage, a vector semantic-field prototype, lexical recall, initial APP logic, exact-KV identity/residency models, deterministic simulators, telemetry codecs and host-side engine projections.

The central unresolved research challenge is not simply to reduce a memory counter. It is to preserve enough useful history, maintain exact source provenance, recover information under strict causal/runtime constraints, and demonstrate that quality and latency remain acceptable.

The next implementation steps must be driven by explicit numerical error budgets, runtime-owned lifecycle hooks, reproducible traces and model-level evidence. Do not promote a hypothesis into a default policy because its simulator or unit tests pass.
