# SGF-RS semantic-field prototype

**Status:** independent experimental algorithm; not a reproduction of the unpublished SGF merge heuristic.

## Input contract

A runtime adapter supplies one observation per token (or per chosen aggregation unit):

- key vector in the pre-position-encoding space when the model uses RoPE;
- value vector;
- absolute source position;
- source record ID, session and token range.

The current implementation is architecture-neutral vector math. It does not extract K/V from a model and does not apply RoPE.

## Well state

Each resident well stores:

- key centroid and value centroid;
- positive integer mass;
- mass-weighted representative position;
- scalar mean-squared key and value dispersion;
- ordered provenance references.

For two wells A and B with masses m_A and m_B, the merged centroid is:

\[
\mu_{A\cup B} = \frac{m_A\mu_A + m_B\mu_B}{m_A+m_B}
\]

The value centroid uses the same weighted update. The pooled mean-squared dispersion is:

\[
\sigma^2_{A\cup B} =
\frac{m_A\sigma_A^2+m_B\sigma_B^2}{m_A+m_B}
+
\frac{m_A m_B}{(m_A+m_B)^2}
\operatorname{MSE}(\mu_A,\mu_B)
\]

This update preserves the second-moment information represented by the two scalar dispersion summaries; it does not preserve the full covariance matrix.

## Independent merge heuristic

When insertion exceeds the fixed slot capacity, the implementation evaluates every pair and merges the minimum-cost pair. Ties are resolved by stable slot iteration order.

\[
C(A,B) =
w_k\operatorname{MSE}(K_A,K_B)
+w_v\operatorname{MSE}(V_A,V_B)
+w_d(\sigma^2_{K_A}+\sigma^2_{K_B}+\sigma^2_{V_A}+\sigma^2_{V_B})
+w_p\frac{|p_A-p_B|}{1+\max(p_A,p_B)}
\]

The weights are explicit configuration, defaulting to key distance 1.0, value distance 0.25, dispersion 0.5 and relative position gap 0.05. These are engineering starting values, not paper parameters or tuned model values. If finite weights and finite vector statistics nevertheless overflow the `f64` cost calculation, the reported merge cost saturates at `f64::MAX`; tie-breaking remains deterministic. The quadratic pair search is acceptable only for a small fixed number of wells; a priority queue or approximate neighbor structure would need separate measurement if capacity grows.

## Approximate attention

For query q, a well's logit is:

\[
s_i(q)=q^T\mu_i+\ln(m_i)
\]

The field applies stable softmax over well logits and combines value centroids. If all keys represented by each well are identical, the log-mass correction exactly accounts for multiplicity within that well. For heterogeneous keys, centroid substitution is approximate; scalar dispersion is diagnostic metadata and does not make the approximation exact.

## Invariants and known limitations

- Field slot count never exceeds configured capacity after a successful ingest.
- Input dimensions and all vector elements are validated; NaN and infinity are rejected.
- Mass addition is checked for integer overflow before mutation.
- Every merge preserves the union of source provenance.
- Long deterministic replay tests check capacity, mass conservation, provenance conservation and identical merge events across repeated runs.
- Exact source payloads remain in the separate orbital store; the field is disposable/rebuildable.
- Representative position is a mass-weighted average, not a RoPE frame mapping.
- No covariance matrix, per-head grouping, layer grouping, quantization, masks, or architecture-specific attention behavior is implemented.
- This prototype does not claim that a real model can consume these wells without a model-specific runtime adapter.

## Required next experiments

1. Compare output and attention error against the uncompressed token set on synthetic vectors with controlled key dispersion.
2. Sweep slot budgets and merge weights; report error distributions, not just averages.
3. Test recency-sensitive and order-sensitive synthetic tasks.
4. Add property tests for numerical bounds and edge cases in attention/merge-cost calculations.
5. Only after vector-level results are reproducible, connect one model adapter and compare against its native KV baseline.
