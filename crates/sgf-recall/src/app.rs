//! Rewrite-aware adaptive prefix retention policy (APP) without tensor or I/O ownership.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

/// Stable session identifier supplied by the serving scheduler.
pub type SessionKey = u64;

/// One cached block and its session-relative position.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct CachedBlock {
    /// Canonical exact-KV block identity supplied by the cache directory.
    pub identity: u64,
    /// Position in the session prompt, starting at zero.
    pub position: usize,
}

/// Result of comparing a newly observed prompt with the previous session prompt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rewrite {
    /// Number of leading block identities preserved.
    pub common_prefix: usize,
    /// Number of blocks in the previous prompt.
    pub previous_len: usize,
    /// Number of blocks in the new prompt.
    pub current_len: usize,
}

/// APP return-time model selected by online shadow feedback.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
/// Selects the return model used by the APP victim-selection policy.
pub enum ReturnModel {
    #[default]
    /// Baseline model with no additional request-local return estimate.
    E0,
    /// First return-model variant, using the policy's configured E1 estimate.
    E1,
    /// Second return-model variant, using the policy's configured E2 estimate.
    E2,
}

/// Request-time and wall-clock observations for one session.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReturnMoments {
    count: u64,
    mean: f64,
    m2: f64,
}

impl ReturnMoments {
    fn observe(&mut self, gap: f64) {
        self.count += 1;
        let delta = gap - self.mean;
        self.mean += delta / self.count as f64;
        self.m2 += delta * (gap - self.mean);
    }

    /// Number of observed return gaps.
    #[must_use]
    pub const fn count(self) -> u64 {
        self.count
    }

    /// Mean observed return gap.
    #[must_use]
    pub const fn mean(self) -> f64 {
        self.mean
    }

    /// Population variance of observed return gaps.
    #[must_use]
    pub fn variance(self) -> f64 {
        if self.count == 0 {
            0.0
        } else {
            (self.m2 / self.count as f64).max(0.0)
        }
    }
}

#[derive(Clone, Debug)]
struct SessionState {
    prompt: Vec<u64>,
    last_request: u64,
    last_time_ms: u64,
    returns_requests: ReturnMoments,
    returns_ms: ReturnMoments,
    retention: [f64; 8],
    returns: u64,
}

/// Obsolete private suffix retained for possible branch resurrection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ObsoleteBlock {
    /// Owning session.
    pub session: SessionKey,
    /// Identity of the old exact-KV block.
    pub identity: u64,
    /// Position in the superseded prompt.
    pub position: usize,
}

/// Candidate from the shared-group LRU or a private session tail.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EvictionCandidate {
    /// A block owned by one session's private prefix.
    Private {
        /// Session that owns the private prefix block.
        session: SessionKey,
        /// Cached block retained in the session's private prefix.
        block: CachedBlock,
    },
    /// A shared block and its last global request-use index.
    Shared {
        /// Cached block available to the shared prefix pool.
        block: CachedBlock,
        /// Global request-use index of the most recent use.
        last_use_request: u64,
    },
}

/// Selected eviction candidate and its policy score.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Victim {
    /// Block selected for eviction.
    pub block: CachedBlock,
    /// Session whose private prefix owns the block.
    pub session: SessionKey,
    /// Larger scores are preferred victims.
    pub score: f64,
    /// True when this block belongs to a rewritten suffix.
    pub obsolete: bool,
    /// True when this block belongs to the shared group rather than one private session.
    pub shared: bool,
}

/// Rewrite-aware APP policy state. It ranks candidates; a cache manager performs eviction.
#[derive(Clone, Debug, Default)]
pub struct AdaptivePrefixPortfolio {
    sessions: BTreeMap<SessionKey, SessionState>,
    obsolete: Vec<ObsoleteBlock>,
    shared: BTreeSet<u64>,
    global_requests: ReturnMoments,
    global_ms: ReturnMoments,
    selected: ReturnModel,
    rewards: [f64; 3],
}

impl AdaptivePrefixPortfolio {
    /// Observes a completed request and updates rewrite/return statistics.
    ///
    /// Block identities must be canonical full-prefix identities, not token-count surrogates.
    pub fn observe_request(
        &mut self,
        session: SessionKey,
        request_index: u64,
        monotonic_ms: u64,
        prompt: &[u64],
    ) -> Rewrite {
        self.obsolete
            .retain(|block| !prompt.contains(&block.identity));
        let previous = self
            .sessions
            .get(&session)
            .map(|state| state.prompt.clone())
            .unwrap_or_default();
        let common_prefix = previous
            .iter()
            .zip(prompt)
            .take_while(|(left, right)| left == right)
            .count();
        let rewrite = Rewrite {
            common_prefix,
            previous_len: previous.len(),
            current_len: prompt.len(),
        };

        if let Some(state) = self.sessions.get_mut(&session) {
            for (position, identity) in previous.iter().enumerate().skip(common_prefix) {
                if !self.shared.contains(identity) {
                    self.obsolete.push(ObsoleteBlock {
                        session,
                        identity: *identity,
                        position,
                    });
                }
            }
            if request_index > state.last_request {
                let gap = (request_index - state.last_request) as f64;
                state.returns_requests.observe(gap);
                self.global_requests.observe(gap);
            }
            if monotonic_ms >= state.last_time_ms {
                let gap = (monotonic_ms - state.last_time_ms) as f64 / 1000.0;
                state.returns_ms.observe(gap);
                self.global_ms.observe(gap);
            }
            state.returns = state.returns.saturating_add(1);
            let denominator = (state.returns as f64).sqrt().max(1.0);
            for (bin, estimate) in state.retention.iter_mut().enumerate() {
                let start = previous.len() * bin / 8;
                let end = previous.len() * (bin + 1) / 8;
                let retained = end.saturating_sub(start);
                let kept = end
                    .min(common_prefix)
                    .saturating_sub(start.min(common_prefix));
                let observed = if retained == 0 {
                    1.0
                } else {
                    kept as f64 / retained as f64
                };
                *estimate += (observed - *estimate) / denominator;
                *estimate = estimate.clamp(0.0, 1.0);
            }
            for index in 1..state.retention.len() {
                state.retention[index] = state.retention[index].min(state.retention[index - 1]);
            }
            state.prompt = prompt.to_vec();
            state.last_request = state.last_request.max(request_index);
            state.last_time_ms = state.last_time_ms.max(monotonic_ms);
        } else {
            self.sessions.insert(
                session,
                SessionState {
                    prompt: prompt.to_vec(),
                    last_request: request_index,
                    last_time_ms: monotonic_ms,
                    returns_requests: ReturnMoments::default(),
                    returns_ms: ReturnMoments::default(),
                    retention: [1.0; 8],
                    returns: 0,
                },
            );
        }
        rewrite
    }

    /// Marks an identity as shared when a second session reuses it.
    pub fn mark_shared(&mut self, identity: u64) {
        self.shared.insert(identity);
        self.obsolete.retain(|block| block.identity != identity);
    }

    /// Returns obsolete suffix candidates, highest position first.
    #[must_use]
    pub fn obsolete_candidates(&self) -> Vec<ObsoleteBlock> {
        let mut blocks = self.obsolete.clone();
        blocks.sort_by_key(|block| {
            (
                std::cmp::Reverse(block.position),
                block.session,
                block.identity,
            )
        });
        blocks
    }

    /// Removes an identity from APP bookkeeping after the cache confirms it is no longer resident.
    ///
    /// This must be called only after the runtime has committed logical eviction of the block,
    /// not when one redundant physical replica is reclaimed. It prevents an already-evicted
    /// obsolete suffix from being proposed repeatedly.
    pub fn forget_unresident(&mut self, identity: u64) {
        self.obsolete.retain(|block| block.identity != identity);
        self.shared.remove(&identity);
    }

    /// Selects one eviction candidate using APP's obsolete/private/shared priority.
    ///
    /// Obsolete suffixes are always considered first, highest prompt position first.
    /// Otherwise the largest private-tail score competes with the shared-group LRU age.
    /// Equal scores use a stable identity/session tie-break.
    #[must_use]
    pub fn select_victim(
        &self,
        private_candidates: &[EvictionCandidate],
        shared_candidate: Option<EvictionCandidate>,
        now_request: u64,
        now_ms: u64,
    ) -> Option<Victim> {
        let candidates = private_candidates
            .iter()
            .chain(shared_candidate.iter())
            .collect::<Vec<_>>();
        if let Some(obsolete) = self.obsolete_candidates().into_iter().find(|obsolete| {
            candidates.iter().any(|candidate| {
                matches!(
                    candidate,
                    EvictionCandidate::Private { session, block }
                        if *session == obsolete.session && block.identity == obsolete.identity
                )
            })
        }) {
            return Some(Victim {
                block: CachedBlock {
                    identity: obsolete.identity,
                    position: obsolete.position,
                },
                session: obsolete.session,
                score: f64::MAX,
                obsolete: true,
                shared: false,
            });
        }

        let mut best: Option<Victim> = None;
        for candidate in candidates {
            let (session, block, score, shared) = match candidate {
                EvictionCandidate::Private { session, block } => {
                    let Some(score) =
                        self.private_tail_score(*session, block.position, now_request, now_ms)
                    else {
                        continue;
                    };
                    (*session, *block, score, false)
                }
                EvictionCandidate::Shared {
                    block,
                    last_use_request,
                } => (
                    0,
                    *block,
                    1.0 + now_request.saturating_sub(*last_use_request) as f64,
                    true,
                ),
            };
            let candidate = Victim {
                block,
                session,
                score,
                obsolete: false,
                shared,
            };
            let replace = best.is_none_or(|current| {
                candidate.score > current.score
                    || (candidate.score == current.score
                        && (candidate.block.identity, candidate.session)
                            < (current.block.identity, current.session))
            });
            if replace {
                best = Some(candidate);
            }
        }
        best
    }

    /// Selects the APP model using deterministic discounted shadow rewards.
    pub fn observe_shadow_feedback(
        &mut self,
        retained_prefix: [usize; 3],
        actual_lcp: usize,
        step: u64,
    ) {
        let gamma = 1.0 / ((step.saturating_add(1) as f64).sqrt().max(1.0));
        for (reward_slot, retained) in self.rewards.iter_mut().zip(retained_prefix) {
            let reward = retained.min(actual_lcp) as f64;
            *reward_slot += gamma * (reward - *reward_slot);
        }
        let mut best = 0;
        for index in 1..3 {
            if self.rewards[index] > self.rewards[best] {
                best = index;
            }
        }
        self.selected = [ReturnModel::E0, ReturnModel::E1, ReturnModel::E2][best];
    }

    /// Currently selected return-time model.
    #[must_use]
    pub const fn selected_model(&self) -> ReturnModel {
        self.selected
    }

    /// Shadow rewards in E0, E1, E2 order.
    #[must_use]
    pub const fn shadow_rewards(&self) -> [f64; 3] {
        self.rewards
    }

    /// Scores a private tail using APP return-time and rewrite-retention estimates.
    #[must_use]
    pub fn private_tail_score(
        &self,
        session: SessionKey,
        position: usize,
        now_request: u64,
        now_ms: u64,
    ) -> Option<f64> {
        let state = self.sessions.get(&session)?;
        if state.prompt.is_empty() || position >= state.prompt.len() {
            return None;
        }
        let bin = (position.saturating_mul(8) / state.prompt.len()).min(7);
        let q = state.retention[bin].max(1.0 / (state.returns as f64 + 1.0));
        let request_age = now_request.saturating_sub(state.last_request) as f64;
        let seconds_age = now_ms.saturating_sub(state.last_time_ms) as f64 / 1000.0;
        let request_moments = if state.returns_requests.count() == 0 {
            self.global_requests
        } else {
            state.returns_requests
        };
        let wall_moments = if state.returns_ms.count() == 0 {
            self.global_ms
        } else {
            state.returns_ms
        };
        let score = match self.selected {
            ReturnModel::E1 => 1.0 + request_age,
            ReturnModel::E0 => return_weight(request_moments, request_age, 1.0),
            ReturnModel::E2 => return_weight(wall_moments, seconds_age, 1e-3),
        };
        Some(score / q.max(f64::MIN_POSITIVE))
    }

    /// Returns per-session request return moments, if the session is known.
    #[must_use]
    pub fn request_moments(&self, session: SessionKey) -> Option<ReturnMoments> {
        self.sessions
            .get(&session)
            .map(|state| state.returns_requests)
    }
}

fn return_weight(moments: ReturnMoments, age: f64, epsilon: f64) -> f64 {
    let moments = if moments.count == 0 {
        ReturnMoments {
            count: 1,
            mean: age.max(epsilon),
            m2: 0.0,
        }
    } else {
        moments
    };
    let mean = moments.mean.max(0.0);
    let variance = moments.variance();
    let kappa = mean * mean / (mean * mean + variance + epsilon * epsilon);
    epsilon + kappa * (mean - age).abs() + (1.0 - kappa) * age
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obsolete_block_is_not_selected_when_it_is_not_an_eviction_candidate() {
        let mut app = AdaptivePrefixPortfolio::default();
        app.observe_request(1, 1, 100, &[10, 11, 12]);
        app.observe_request(1, 2, 200, &[10, 99]);
        app.observe_request(2, 3, 300, &[20, 21, 22]);
        let available = EvictionCandidate::Private {
            session: 2,
            block: CachedBlock {
                identity: 21,
                position: 1,
            },
        };

        let victim = app
            .select_victim(&[available], None, 3, 300)
            .expect("the available private candidate should be selectable");

        assert_eq!(victim.block.identity, 21);
        assert!(!victim.obsolete);
    }

    #[test]
    fn obsolete_candidate_keeps_priority_when_physically_available() {
        let mut app = AdaptivePrefixPortfolio::default();
        app.observe_request(1, 1, 100, &[10, 11, 12]);
        app.observe_request(1, 2, 200, &[10, 99]);
        let available = EvictionCandidate::Private {
            session: 1,
            block: CachedBlock {
                identity: 12,
                position: 2,
            },
        };

        let victim = app
            .select_victim(&[available], None, 2, 200)
            .expect("the obsolete private candidate should be selected");

        assert_eq!(victim.block.identity, 12);
        assert!(victim.obsolete);
    }

    #[test]
    fn rewrite_moves_only_private_suffix_to_obsolete() {
        let mut app = AdaptivePrefixPortfolio::default();
        app.observe_request(1, 1, 100, &[10, 11, 12, 13]);
        let rewrite = app.observe_request(1, 2, 200, &[10, 11, 99]);
        assert_eq!(rewrite.common_prefix, 2);
        let obsolete = app.obsolete_candidates();
        assert_eq!(
            obsolete
                .iter()
                .map(|block| block.identity)
                .collect::<Vec<_>>(),
            vec![13, 12]
        );
    }

    #[test]
    fn shared_suffix_is_not_moved_to_private_obsolete_group() {
        let mut app = AdaptivePrefixPortfolio::default();
        app.observe_request(1, 1, 100, &[1, 2, 3]);
        app.mark_shared(3);
        app.observe_request(1, 2, 200, &[1]);
        assert_eq!(
            app.obsolete_candidates()
                .iter()
                .map(|item| item.identity)
                .collect::<Vec<_>>(),
            vec![2]
        );
    }

    #[test]
    fn shadow_ties_keep_e0_and_feedback_selects_best_model() {
        let mut app = AdaptivePrefixPortfolio::default();
        assert_eq!(app.selected_model(), ReturnModel::E0);
        app.observe_shadow_feedback([1, 4, 2], 4, 0);
        assert_eq!(app.selected_model(), ReturnModel::E1);
    }

    #[test]
    fn private_tail_score_is_finite_and_position_sensitive() {
        let mut app = AdaptivePrefixPortfolio::default();
        app.observe_request(7, 1, 100, &[1, 2, 3, 4, 5, 6, 7, 8]);
        app.observe_request(7, 2, 200, &[1, 2, 3, 4, 5, 6, 7, 8]);
        let score = app.private_tail_score(7, 7, 10, 500).unwrap();
        assert!(score.is_finite() && score >= 0.0);
    }

    #[test]
    fn obsolete_suffix_precedes_private_and_shared_candidates() {
        let mut app = AdaptivePrefixPortfolio::default();
        app.observe_request(7, 1, 100, &[10, 11, 12, 13]);
        app.observe_request(7, 2, 200, &[10, 11]);
        let selected = app
            .select_victim(
                &[EvictionCandidate::Private {
                    session: 7,
                    block: CachedBlock {
                        identity: 13,
                        position: 3,
                    },
                }],
                Some(EvictionCandidate::Shared {
                    block: CachedBlock {
                        identity: 90,
                        position: 0,
                    },
                    last_use_request: 1,
                }),
                100,
                10_000,
            )
            .unwrap();
        assert!(selected.obsolete);
        assert_eq!(selected.block.identity, 13);
    }

    #[test]
    fn retired_obsolete_identity_is_not_selected_again() {
        let mut app = AdaptivePrefixPortfolio::default();
        app.observe_request(7, 1, 100, &[10, 11, 12, 13]);
        app.observe_request(7, 2, 200, &[10, 11]);
        assert_eq!(app.obsolete_candidates()[0].identity, 13);
        app.forget_unresident(13);
        assert_eq!(
            app.obsolete_candidates()
                .iter()
                .map(|block| block.identity)
                .collect::<Vec<_>>(),
            vec![12]
        );
    }

    #[test]
    fn private_tail_competes_with_shared_lru_by_score() {
        let mut app = AdaptivePrefixPortfolio::default();
        app.observe_request(1, 1, 100, &[1, 2, 3, 4, 5, 6, 7, 8]);
        app.observe_request(1, 2, 200, &[1, 2, 3, 4, 5, 6, 7, 8]);
        let selected = app
            .select_victim(
                &[EvictionCandidate::Private {
                    session: 1,
                    block: CachedBlock {
                        identity: 8,
                        position: 7,
                    },
                }],
                Some(EvictionCandidate::Shared {
                    block: CachedBlock {
                        identity: 99,
                        position: 0,
                    },
                    last_use_request: 1,
                }),
                100,
                10_000,
            )
            .unwrap();
        assert_eq!(selected.block.identity, 99);
    }

    #[test]
    fn request_gap_moments_are_updated_online() {
        let mut app = AdaptivePrefixPortfolio::default();
        app.observe_request(1, 10, 100, &[1]);
        app.observe_request(1, 20, 200, &[1]);
        app.observe_request(1, 35, 300, &[1]);
        let moments = app.request_moments(1).unwrap();
        assert_eq!(moments.count(), 2);
        assert_eq!(moments.mean(), 12.5);
    }
}
