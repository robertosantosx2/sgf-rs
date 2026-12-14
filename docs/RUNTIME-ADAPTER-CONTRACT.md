# Runtime adapter contract (design only)

**Status:** proposed interface contract; no model adapter is implemented.

## Purpose and non-goals

Define the evidence and invariants required before SGF-RS can intercept a model's key/value (KV) state. This document does not claim compatibility with any model, replace native attention, or define unpublished SGF paper internals.

## Adapter boundary

An adapter must be model-family-specific and must declare, at construction time:

- model/config fingerprint and tokenizer identity;
- layer count and attention-layer map (including hybrid/global/local patterns);
- query-head and KV-head counts, head dimension, tensor dtype and layout/strides;
- RoPE variant, theta/scaling parameters, position origin and any per-layer differences;
- causal-mask and sliding-window semantics;
- whether keys are captured before or after positional transformation;
- supported cache operations and exact fallback path.

Reject unknown or inconsistent configurations. Do not infer architecture from tensor dimensions alone.

## Position and RoPE invariants

The current field stores representative scalar positions; that is not a reversible RoPE representation. A future adapter must choose and test one explicit strategy: retain keys in a canonical pre-RoPE frame and apply the exact model transform at use time, or retain sufficient positional metadata to invert/reconstruct the transform without loss. If neither can be proven for a model, disable field attention for that layer and retain native KV.

Never average already-rotated keys from different positions and label the result exact. RoPE scaling, YaRN/NTK variants, partial rotary dimensions and multi-axis position schemes require explicit handling.

## GQA/MQA and hybrid attention

Map each query head to the correct KV head using the model's declared grouping. Keep independent state where layer/head semantics differ. Local-window layers must preserve their native eviction/mask rules; global layers must not silently inherit local-window behavior. Quantized caches require a separate quantization contract and error budget.

## Causality and restoration

A recall result is not automatically a valid KV cache entry. Exact restoration must preserve token order, absolute positions, layer/head identity, dtype, mask visibility and causal dependencies. Missing or ambiguous metadata must cause a safe fallback, never fabricated KV tensors.

## Required adapter API behavior

A future API should expose explicit capability negotiation, capture, bounded-field update, orbital lookup, restoration validation and fallback. Operations that can fail return typed errors. No public boolean mode switches; use enums for policy choices. Borrowed tensor views must not outlive their backing model buffers.

## Acceptance gates

1. Unit fixtures for every declared tensor layout and head mapping.
2. RoPE round-trip tests across positions, scaling modes and rotary dimensions.
3. Causal-mask equivalence tests including reordered and recalled records.
4. Exact native-KV fallback when any capability is unsupported.
5. Same-model differential tests against native attention, with a predeclared error budget.
6. BeautifulRust review and full CI before merging implementation.

Until these gates pass, the only supported behavior remains the current standalone vector-field prototype.