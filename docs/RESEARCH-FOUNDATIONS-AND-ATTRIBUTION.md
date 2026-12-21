# SGF Research Foundations and Attribution

**Status:** canonical research orientation for SGF-RS.
**Last reviewed:** 2026-12-21.
**Implementation status:** experimental Phase 1; no production inference integration.
**Normative rule:** distinguish the published method, independent implementations, SGF-RS hypotheses, and measured SGF-RS behavior.

## 1. Research question

Can a pretrained language model retain useful information from a history much longer than its ordinary resident KV cache, while keeping resident memory bounded, preserving exact source material separately, and retrieving the right details when needed?

SGF-RS investigates this question through a clean-room Rust prototype. It does not claim to reproduce the complete Semantic Gravity Fields (SGF) system, replace a live engine's KV cache, or reproduce published long-context scores.

## 2. Primary scientific reference

**Curtis Siemens**, *Fixed Memory, Long Context: Semantic Gravity Fields for Unmodified Language Models*, arXiv:2612.17084v1, submitted 2026-12-10.

- Abstract and versions: https://arxiv.org/abs/2612.17084
- HTML: https://arxiv.org/html/2612.17084v1
- PDF: https://arxiv.org/pdf/2612.17084

The paper proposes a training-free replacement for the growing KV cache of an unmodified, pretrained model. Its architecture separates:

1. **Resident Semantic Gravity Field:** a bounded resident representation of the history already processed.
2. **Recent/active context:** exact recent state used alongside the field.
3. **Orbital Memory:** external persistence for exact historical records that may be needed later.
4. **Orbital Recall:** selection and reintroduction of relevant historical material when a later request needs it.

The paper describes semantic wells, mass-weighted representations, a positional/read frame, and the interaction between compressed resident state and exact external memory. Its key conceptual distinction is between retaining a bounded representation of the history and preserving exact details outside that representation.

### 2.1 Results: attribution and limits

The paper reports results on Gemma 4 E2B, approximately two billion effective parameters, trained to a 128K context. It reports approximately 19 MB of resident SGF state over input lengths from 4K to 4M tokens, and RULER scores including 87.1 at 128K, 86.3 at 1M, 80.7 at 2M, and 82.4 at 4M. It also reports long-running conversation experiments.

These are **author-reported results**. They are not measurements from SGF-RS, LEONES, the MSI, Strata, TensorFold, or llm.asm. The resident-field figure is not total process memory: it excludes model weights and does not erase the costs of orbital storage, indexing, I/O, recall, rehydration, temporary buffers, or runtime overhead.

The paper's PDF states "patent pending". Public availability of a paper is not a patent clearance, commercial-use permission, or a complete software license. SGF-RS makes no legal conclusion about freedom to operate. Any commercial distribution or implementation decision requires an appropriate intellectual-property review.

## 3. Independent engineering reference

**Kyle "esSOBi" Stone**, [data2json/sgf](https://github.com/data2json/sgf), is an independent clean-room software implementation of ideas from Siemens's paper. It is an engineering reference, not a second academic paper and not an SGF-RS dependency.

The LEONES foundation review records engineering topics visible in that repository: preallocated GPU field storage, hybrid-attention handling, bounded positional mapping, an orbital store/index, admission and retrieval heuristics, and KV rehydration. Its README reports a separate Qwen3.5-0.8B experiment and a 16.63 MB resident-cache figure. Those figures belong to Stone's repository and must never be merged with Siemens's Gemma 4 E2B results.

SGF-RS may study publicly visible behavior and published interfaces. It MUST NOT copy source code, assume undocumented behavior, or treat a maintainer-reported benchmark as independently reproduced evidence.

## 4. What SGF-RS independently implements

The Rust workspace currently provides research components for:

- validated domain types, token ranges, provenance, and fidelity labels;
- a bounded exact recent window;
- a fixed-capacity vector field with weighted key/value centroids, mass, representative positions, merge-cost hypotheses, and provenance union;
- append-only exact-source persistence with versioned framing and corruption detection;
- deterministic lexical recall and a caller-supplied write policy;
- an initial rewrite-aware Adaptive Prefix Portfolio (APP) policy;
- exact-KV compatibility manifests, chained-prefix identity interfaces, an in-process replica directory, pin-aware reclamation, and transfer-commit primitives;
- deterministic single-pool and multi-tier simulators and synthetic trace replay;
- a safe telemetry codec and host-side engine metadata adapters.

This is a set of testable components and contracts. It is not a complete implementation of the paper's model-facing algorithm.

## 5. Mathematical interpretation and explicit hypotheses

For a well representing keys k_j and values v_j with mass m, a natural weighted centroid is:

$$
\mu_K = \frac{1}{m}\sum_j k_j, \qquad
\mu_V = \frac{1}{m}\sum_j v_j
$$

A mass-corrected representative attention logit can use:

$$
s(q) = q^T\mu_K + \ln(m)
$$

The ln(m) correction restores the multiplicity contribution only in the special case where the represented keys are identical. For heterogeneous keys, replacing multiple logits with one centroid is approximate; it does not recover the original attention distribution. Dispersion statistics and output-error measurements are therefore necessary.

The current SGF-RS merge-cost weights and formula are engineering hypotheses. They are not claimed to be Siemens's unpublished implementation details or Stone's exact algorithm. The implementation and documentation must keep that attribution explicit.

## 6. Fidelity vocabulary

Use these terms consistently:

- **Exact source:** original stored payload or original native KV bytes, with identity and provenance.
- **Exact KV block:** an engine-native KV block whose compatibility and physical validity are confirmed by the owning runtime.
- **Approximate semantic representation:** a centroid/well or other compressed representation that does not promise reconstruction of the original K/V.
- **Summary:** derived text or structured synopsis; not an original KV object.
- **Recall candidate:** a record selected for possible reintroduction; selection is not proof that the model will use it correctly.
- **Rehydrated native KV:** a runtime-created KV state reconstructed under a specific model, position, causal, and layout contract. SGF-RS does not currently implement this.

Never use "exact", "lossless", "restored", or "equivalent" for an approximate centroid or a lexical recall result.

## 7. Relationship to the CoRE/APP research

A second primary paper informs the exact-KV residency work:

**Chaofan Ling et al.**, *Coordinated KV Cache Residency and Adaptive Prefix Eviction for Agentic LLM Serving*, arXiv:2612.16206v1, 2026-12-10.

- https://arxiv.org/abs/2612.16206
- https://arxiv.org/html/2612.16206v1

This paper addresses a different layer from Siemens's SGF work:

- SGF concerns bounded semantic representation and exact-detail recall.
- CoRE concerns globally coordinated residency and reachability of exact KV blocks across instances and tiers.
- APP concerns rewrite-aware retention and eviction of inactive prefix blocks.

They are complementary research lines, not interchangeable algorithms. The exact-KV control plane must never treat an SGF centroid or orbital source record as a native KV block.

LEONES's CoRE/APP dossier is explicitly RESEARCH_ONLY / REVIEWED; its published results remain external claims. SGF-RS has a partial independent policy/simulator implementation, not a reproduced distributed serving system.

## 8. Required attribution in future work

Any new paper comparison, benchmark, README, release note, or integration proposal MUST identify:

1. the original paper/repository and exact version or commit;
2. whether a statement is a paper claim, upstream implementation claim, SGF-RS implementation fact, test result, simulation, or hardware measurement;
3. model, runtime, hardware, context length, cache geometry, and workload where relevant;
4. what is excluded from memory and latency accounting;
5. whether the result has been independently reproduced;
6. known limitations and incompatible assumptions.

A citation does not transfer correctness, performance, license rights, or runtime compatibility to SGF-RS.

## 9. LEONES source-of-truth records

- [LEONES SGF research dossier](https://github.com/robertosantosx2/LEONES/blob/main/docs/subprojects/SGF/README.md)
- [LEONES SGF foundations review (English)](https://github.com/robertosantosx2/LEONES/blob/main/docs/research/sgf-foundations-review-2026-12-15.en.md)
- [LEONES research project index](https://github.com/robertosantosx2/LEONES/blob/main/docs/research/RESEARCH-PROJECTS-INDEX.md)
- [SGF-RS algorithm review](../research/ALGORITHM-REVIEW.md)
- [SGF-RS implementation status](../IMPLEMENTATION-STATUS.md)
- [SGF-RS engine integration contract](ENGINE-INTEGRATION-ARCHITECTURE.md)

LEONES remains the research archive and cross-project provenance record. SGF-RS remains the independent Rust implementation and executable contract repository.
