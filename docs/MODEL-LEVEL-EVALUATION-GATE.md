# Model-level SGF evaluation gate

**Status:** experimental protocol; no model-level SGF-RS result is currently available.

## Objective

Determine whether a future model-specific adapter preserves useful model behavior while reducing resident KV memory. Synthetic vector sweeps are necessary diagnostics but cannot answer this question.

## Baselines

Run identical model weights, tokenizer, prompts, token positions, masks, dtype and hardware for:

1. native full KV cache (quality and latency reference);
2. native sliding-window cache where supported;
3. exact-source external retrieval baseline;
4. SGF-RS adapter with explicitly recorded field and recall settings.

Do not compare different model revisions or silently change context/position settings between arms.

## Workload strata

Include short and long contexts, repeated facts, conflicting updates, temporal facts, exact quotations, entity disambiguation, multi-hop references, recency-sensitive questions, distractors and adversarially similar records. Publish prompts and dataset hashes where licensing permits. Keep train/tuning and held-out evaluation sets separate.

## Required measurements

- Peak and steady-state process RSS and GPU allocation, measured externally;
- native KV bytes, resident field bytes, orbital-store bytes and index bytes separately;
- prefill throughput, decode throughput, time-to-first-token and per-token latency distributions;
- recall latency and retrieved-record count;
- exact-match retrieval, answer exact match, task score and human adjudication protocol;
- native-attention output error where a mathematically comparable path exists;
- failure/fallback counts and unsupported-layer coverage.

Report p50, p95, worst case, sample count, hardware/software versions, commit SHA, model hash and full command line. Preserve raw per-example outputs and machine-readable summaries.

## Correctness gates

1. Native full-KV baseline is stable and reproducible.
2. Adapter capability map covers every active attention layer or explicitly falls back to native KV.
3. Position, RoPE, GQA/MQA, hybrid-layer and causal-mask tests pass for the target model.
4. No recalled record is injected without validated provenance, position and layer/head mapping.
5. Define numerical and task-quality non-inferiority thresholds before examining held-out results.
6. Report confidence intervals or paired uncertainty analysis; do not infer confidence from a small synthetic seed sweep.
7. Any memory reduction is measured at process and device level, not inferred from payload-only accounting.

## Promotion decision

A model is supported only for the exact tested configuration. Publish pass/fail by layer family and workload stratum. Unsupported cases remain native. No general long-context, quality, speed or memory claim may be made from one model or one benchmark.

## Current status

No model adapter, GPU kernel, TensorFold integration or real-model benchmark exists in the current repository. These gates are prerequisites, not evidence that the gates have been met.