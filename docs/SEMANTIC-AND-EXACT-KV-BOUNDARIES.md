# Semantic Memory and Exact KV: Contracts and Ownership Boundaries

**Status:** normative architecture guidance for SGF-RS research and adapters.
**Scope:** semantic field, orbital source records, exact native KV, CoRE/APP and engine integration.

## 1. The two memory domains

SGF-RS coordinates two different domains. They may cooperate, but they must not be collapsed into one data model.

### 1.1 Semantic-history domain

This domain represents information about previously processed history:

- semantic wells and centroids;
- mass and dispersion;
- representative positions;
- source provenance;
- exact source records stored outside the resident field;
- recall candidates and fidelity metadata.

A semantic well is an approximation. Its mass records how much source material it represents; mass does not make the centroid lossless. Provenance supports traceability; it does not reconstruct the original K/V tensor.

### 1.2 Exact-KV domain

This domain represents native attention state:

- model- and runtime-compatible logical blocks;
- exact tensor layout, dtype/quantization and dimensions;
- prefix order and causal position;
- physical allocations/replicas;
- pins, leases, generations and transfer lifetimes;
- engine-confirmed publication, restore and reclamation.

A block is reusable only when the runtime confirms compatibility and validity. A token-prefix digest alone is insufficient.

## 2. No implicit conversion

The following conversions are forbidden unless a model-specific, versioned and tested operation explicitly defines them:

- semantic centroid -> original KV block;
- orbital text record -> KV snapshot;
- summary -> exact source;
- KV block from one runtime -> KV block in another runtime;
- compressed tile -> attention-readable page without a validated decoder and publication barrier;
- logical directory entry -> physical allocation ownership.

A future restore/rehydration operation must declare the source fidelity, target model/runtime manifest, position/RoPE semantics, causal extent, layout conversion, validation and failure rollback. It must not be represented as a generic cast.

## 3. Exact identity and fail-closed behavior

The compatibility manifest should include, where applicable:

- engine family, runtime ABI and exact source commit/build;
- model architecture, immutable weights/checkpoint digest and model configuration;
- tokenizer and chat-template digests;
- adapter/LoRA and execution mode;
- layer map, including attention and recurrent/hybrid layers;
- query/KV head geometry, head dimension and GQA/MQA grouping;
- K/V dtype, codec version, quantization metadata, physical layout, strides and page/tile geometry;
- RoPE variant/scaling, position origin and partial-rotary semantics;
- causal mask, sliding window and attention implementation;
- multimodal payload identity and patch/frame geometry;
- parallelism topology, backend/device and runtime-specific KV ABI;
- tenant/security namespace and process/arena generation.

Unknown or mismatched fields mean cache miss. Never guess a default geometry, reinterpret unknown bytes, or reuse a block because its token IDs happen to match.

The current digest provider is injected. A caller-supplied u64 handle is a prototype identifier, not a cryptographic production identity. Production identity must use a collision-resistant digest over a canonical, versioned manifest and prefix chain.

## 4. Logical identity and physical replicas

One logical KV block may have multiple physical replicas. Track separately:

- logical block identity;
- physical location and generation;
- unique bytes versus duplicate bytes;
- active pins and in-flight transfer references;
- verified source and destination state;
- directory publication sequence.

Do not force a false single-copy invariant during active reads or transfers. Do enforce that the last verified reachable copy is never released before a replacement has been fully written, validated and committed.

## 5. Transfer and reclamation protocol

The generic control-plane contract is:

1. validate compatibility and source generation;
2. acquire a source pin/lease;
3. reserve destination capacity;
4. copy or reconstruct into an unpublished destination;
5. verify content and metadata;
6. publish destination under a new generation;
7. update the logical directory atomically or with an explicitly specified consistency protocol;
8. release source only after commit and after all readers/transfer references have drained.

On failure, retain the authoritative source. A stale completion must not resurrect an older generation. If directory state is unavailable or uncertain, degrade to miss/recompute rather than unsafe reuse.

SGF-RS may model and validate these transitions. The engine owns native buffers, streams, fences, page tables and physical reclamation.

## 6. Prefix and rewrite semantics

A request can reuse only its longest reachable contiguous prefix. A later cached block after a missing earlier block does not extend the reusable frontier.

For session prompt rewrite, compare canonical full block identities and compute the longest common prefix (LCP). Blocks in the old private suffix become obsolete candidates, not immediately invalid memory. A branch may later return to an earlier lineage. Shared blocks require shared-demand accounting and cannot be scored as if one session exclusively owns them.

APP ranks only inactive, unpinned, engine-confirmed candidates. It never frees a block. CoRE coordinates reachability and replicas; it does not redefine the codec.

## 7. Engine ownership constraints

- **TensorFold:** native radix store, KV pool, leases, pins, host/device tickets and reclaim chain own the physical lifecycle. SGF consumes observations and requests advisory candidates.
- **Strata:** native conversation cache/checkpoint owner controls K/V images, stage groups and asynchronous copies. A pending copy or pinned shared prefix is not reclaimable. Layer-split groups must be treated atomically.
- **llm.asm:** native scheduler owns pages, refcounts, COW, radix prefixes, slots and work completion. SGF observes copied work metadata and proposes policy; it does not own scheduler pointers or invoke eviction without a native integration contract.

Never normalize different page sizes into a fake universal physical page. Strata QSA pages, KVarN canonical tiles, llm.asm scheduler pages and TensorFold family pages are distinct geometries.

## 8. Failure and observability requirements

At minimum expose:
- cache miss reason and compatibility mismatch;
- logical and physical identity/generation;
- reachable prefix frontier;
- active/pinned and in-flight bytes;
- unique and duplicate bytes by tier;
- promotion/demotion/transfer outcome;
- eviction proposal versus engine-confirmed reclaim;
- rollback/fallback/recompute counts;
- fidelity level of any semantic or recalled content.

Counters derived from a simulator must be labelled simulated. Payload bytes are not process RSS or VRAM. Estimated transfer cost is not measured latency.

## 9. Security and privacy

The current orbital store is experimental. Its checksum detects accidental corruption, not malicious tampering. It does not provide encryption, authenticated writers, deletion, compaction, multi-process writer coordination or complete crash recovery. Caller-supplied sensitivity signals are not a privacy classifier.

Do not put secrets, credentials, private prompts or sensitive personal data into experimental orbital storage or committed fixtures. Any future production store requires explicit tenant isolation, access control, encryption/key lifecycle, retention/deletion policy, auditability and authenticated integrity.

## 10. Required tests before runtime activation

- manifest mismatch and unknown-version fail-closed tests;
- prefix chain, hole and LCP rewrite tests;
- duplicate logical block with multiple physical replicas;
- active pin and in-flight transfer exclusion;
- generation fencing and stale completion rejection;
- source retention on failed copy/verification;
- destination publication only after complete validation;
- partial tile and accepted-prefix restore;
- stage-group atomicity and asynchronous copy completion;
- cancellation, process restart and reconciliation;
- property/fault tests for event-order permutations;
- engine differential restore and output-quality tests.

A green unit-test suite is necessary but does not prove native runtime integration or performance.
