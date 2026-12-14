# Adaptive Prefix Portfolio (APP) eviction specification

**Status:** algorithm specification plus an initial pure-Rust APP policy in `sgf-recall::app`. The policy ranks candidates but does not own or evict KV tensors.

The initial policy implements LCP rewrite detection, obsolete private suffix tracking, eight relative-position retention estimates, per-session/global request and wall-clock return moments, E0/E1/E2 reward selection, private-tail scoring, and obsolete-first arbitration between private candidates and a caller-supplied shared-group LRU candidate. The caller must report shared-block transitions and supply candidate state. Full shadow allocations, admission reservation, active pin exclusion and physical eviction remain unimplemented.

## Objective

Select inactive KV prefix victims under a shared pool budget to maximize future contiguous-prefix reuse for interleaved agent sessions. This policy complements the CoRE residency plane; it does not manage tensor transfer or directory consistency.

## Inputs and canonical session state

Each completed request supplies tenant namespace, session/trajectory ID, globally monotonic request index, monotonic arrival time, canonical sequence of full block identities, and prompt lineage/branch ID where available. Compute LCP in full block identities against the previous committed prompt for that session. Never infer a rewrite from token count alone.

A session update must distinguish append, rewrite/truncation, branch switch and return to an earlier branch. Initial version tracks one active lineage per session; branch-aware retention is a later extension. A branch resurrection can make an obsolete suffix useful again, so obsolete entries are candidates, not immediately invalid/deleted data.

## Block groups

- Private(session, position): first inserted by one session and not yet reused by another.
- Shared: accessed by multiple sessions; no single session's revisit model represents its demand.
- Obsolete(session, old_lineage, position): private suffix beyond the latest LCP after a rewrite. This group is preferred for eviction, ordered from highest position (tail) downward.

When another session reuses a private block, move it to Shared. Each private group exposes only its highest resident position as a victim candidate. The shared group exposes its LRU block, scored on the active return-time axis.

## Rewrite retention model

Partition each session's latest prompt into M=8 relative-position bins. Initialize each bin retention estimate q_s[j]=1. On the nth return, compute the fraction y_j of bin j that lies within the observed LCP and update:

q_s[j] <- q_s[j] + (y_j - q_s[j]) / sqrt(n).

For block p, use q_eff=max(q_s[bin(p)], 1/(N_s+1)) to bound the effect of one rewrite on a young session. Retention estimates should remain non-increasing with position; test and clamp only for numerical drift, not by hiding invalid inputs. Private victim score is W(session)/q_eff(position); highest score is evicted. Obsolete suffixes are evicted before regular candidates.

## Return-time portfolio

Maintain online mean and variance of revisit gaps both in global request-index units and wall-clock seconds, per session and globally as fallback. Use numerically stable incremental updates and explicitly handle the first sample, zero variance, no session samples and no global samples.

- E0: request-axis periodicity/recency blend. epsilon=1 request; W=epsilon + kappa*abs(mu-age) + (1-kappa)*age.
- E1: pure request recency W=1+request_age, while retaining APP groups and rewrite estimates.
- E2: wall-clock periodicity/recency blend with epsilon=1e-3 seconds.

kappa=mu^2/(mu^2+variance+epsilon^2). If no per-session samples exist, use global moments; if those are empty, use documented deterministic defaults. Use monotonic time for durations; wall-clock jumps must not make ages negative. Persist or reset statistics under an explicit policy; correctness must not depend on stale predictor state.

## Online selection with shadow allocations

Keep three shadow models with one retained-prefix length per session. Each has a capacity-normalized simulated allocation and receives feedback equal to the contiguous prefix it would have retained on the actual session return. Update discounted reward with gamma_t=1/sqrt(t+1) and choose the model with maximum reward; tie order E0, E1, E2; E0 starts first. Switching changes victim scoring only; it must not rewrite actual residency or invalidate blocks.

The paper's shadow allocator reserves one block for the incoming admission. This implementation detail must be represented explicitly in the simulator and validated against edge cases (capacity 0/1, first request, longer rewrite, shorter prompt, empty session, duplicate block, shared block).

## Victim order

1. Highest-position obsolete suffix block, if any.
2. Compare each session's private tail candidate against the shared group's LRU candidate under the selected model.
3. Deterministic tie-break: older group/session request, then stable session/identity ordering. Avoid nondeterministic hash-map iteration.

Active/pinned blocks are not candidates. If no inactive victim exists, admission must backpressure or fall back to recomputation; never evict a live request's KV.

## Required tests

- Append-only sequence reduces to q=1 and model score behavior as specified.
- LCP shorter than previous prompt moves precisely the private suffix to Obsolete.
- Repeated branch rewrite and return do not corrupt block identity.
- Shared block reuse moves it out of private group exactly once.
- Eight-bin updates remain bounded and non-increasing.
- E0/E1/E2 are deterministic, finite and unit-consistent.
- Shadow model feedback and tie order are reproducible.
- Active blocks never selected; no-candidate behavior is explicit.
- Request interleaving changes request-axis age independently of wall-clock gap.

## Operational constraints

The paper's shadow allocation is O(M S log S) per request (M=8, S active sessions). Measure this against request rate and session cardinality. Bound inactive session metadata with a documented lifecycle; do not silently forget statistics while blocks remain resident. Expose current selected model, per-model reward, obsolete bytes, per-session retention profile, and victim reason for observability.
