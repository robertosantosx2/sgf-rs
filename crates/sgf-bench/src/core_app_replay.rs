//! Paired CoRE event and APP residency replay for deterministic synthetic workloads.
//!
//! The harness validates both state machines over one replay invocation. It does not claim
//! that CoRE events drive APP decisions: event-to-policy translation remains a separate gate.

use crate::core_replay::CoreReplayTrace;
use crate::tiered::{TieredCache, TieredConfig, TieredMetrics};
use sgf_cache::{EventReplayError, EventReplayMetrics};

/// One synthetic agentic request supplied to the APP-aware tiered simulator.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AgenticRequest {
    /// Synthetic requesting instance.
    pub instance: u32,
    /// Stable synthetic session identifier.
    pub session: u64,
    /// Monotonic request sequence within the replay.
    pub request_index: u64,
    /// Monotonic logical timestamp used by the APP policy.
    pub monotonic_ms: u64,
    /// Ordered exact-prefix block identities.
    pub prompt: Vec<u64>,
}

/// Runs a CoRE trace and an APP request sequence as paired deterministic simulations.
#[derive(Clone, Debug)]
pub struct CoreAppReplay {
    /// CoRE directory events to validate.
    pub core_trace: CoreReplayTrace,
    /// Agentic requests to replay through APP-aware tiered residency.
    pub requests: Vec<AgenticRequest>,
    /// Local and host capacity plus abstract transfer costs.
    pub tiered_config: TieredConfig,
}

/// Results from both replay engines.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CoreAppReplayMetrics {
    /// CoRE directory event metrics.
    pub core: EventReplayMetrics,
    /// APP-aware tiered residency metrics.
    pub tiered: TieredMetrics,
    /// Reachable exact-prefix frontier for each request.
    pub prefix_frontiers: Vec<usize>,
    /// Final (local HBM, host) block occupancy.
    pub final_occupancy: (usize, usize),
}

impl CoreAppReplay {
    /// Replays both deterministic state machines and returns their metrics.
    ///
    /// The CoRE trace is validated first. APP requests then run in their supplied order.
    /// The two simulations share the replay invocation, not a live event adapter.
    ///
    /// # Errors
    ///
    /// Returns the first CoRE event validation or directory transition error.
    pub fn replay(&self) -> Result<CoreAppReplayMetrics, EventReplayError> {
        let core = self.core_trace.replay()?;
        let mut tiered = TieredCache::new(self.tiered_config);
        let prefix_frontiers = self
            .requests
            .iter()
            .map(|request| {
                tiered.access_agentic(
                    request.instance,
                    request.session,
                    request.request_index,
                    request.monotonic_ms,
                    &request.prompt,
                )
            })
            .collect();

        Ok(CoreAppReplayMetrics {
            core,
            tiered: tiered.metrics(),
            prefix_frontiers,
            final_occupancy: tiered.occupancy(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_replay::synthetic_transfer_trace;

    #[test]
    fn paired_replay_preserves_core_transfer_and_app_residency_invariants() {
        let replay = CoreAppReplay {
            core_trace: synthetic_transfer_trace(),
            requests: vec![
                AgenticRequest {
                    instance: 0,
                    session: 7,
                    request_index: 1,
                    monotonic_ms: 100,
                    prompt: vec![1, 2, 3],
                },
                AgenticRequest {
                    instance: 0,
                    session: 7,
                    request_index: 2,
                    monotonic_ms: 200,
                    prompt: vec![1, 4, 5],
                },
            ],
            tiered_config: TieredConfig {
                local_capacity_blocks: 3,
                host_capacity_blocks: 8,
                peer_cost: 3,
                host_cost: 8,
                recompute_cost: 20,
            },
        };

        let metrics = replay.replay().unwrap();

        assert_eq!(metrics.core.events, 11);
        assert_eq!(metrics.core.transfers_committed, 1);
        assert_eq!(metrics.core.evictions_committed, 1);
        assert_eq!(metrics.core.active_sessions, 0);
        assert_eq!(metrics.tiered.requests, 2);
        assert_eq!(metrics.prefix_frontiers, vec![0, 1]);
        assert!(metrics.tiered.local_evictions > 0);
        assert_eq!(metrics.final_occupancy.0, 3);
    }

    #[test]
    fn paired_replay_fails_before_running_app_when_core_trace_is_invalid() {
        let mut core_trace = synthetic_transfer_trace();
        core_trace.events[2].sequence = 2;
        let replay = CoreAppReplay {
            core_trace,
            requests: vec![AgenticRequest {
                instance: 0,
                session: 1,
                request_index: 1,
                monotonic_ms: 1,
                prompt: vec![1],
            }],
            tiered_config: TieredConfig {
                local_capacity_blocks: 1,
                host_capacity_blocks: 1,
                peer_cost: 1,
                host_cost: 1,
                recompute_cost: 1,
            },
        };

        assert!(matches!(
            replay.replay(),
            Err(EventReplayError::InvalidEnvelope(
                sgf_cache::EventError::NonMonotonicSequence
            ))
        ));
    }
}
    #[test]
    fn paired_replay_is_repeatable_without_cross_invocation_state_leaks() {
        let replay = CoreAppReplay {
            core_trace: synthetic_transfer_trace(),
            requests: vec![
                AgenticRequest {
                    instance: 0,
                    session: 41,
                    request_index: 1,
                    monotonic_ms: 100,
                    prompt: vec![10, 11, 12],
                },
                AgenticRequest {
                    instance: 1,
                    session: 42,
                    request_index: 1,
                    monotonic_ms: 200,
                    prompt: vec![10, 13],
                },
            ],
            tiered_config: TieredConfig {
                local_capacity_blocks: 2,
                host_capacity_blocks: 4,
                peer_cost: 3,
                host_cost: 8,
                recompute_cost: 20,
            },
        };

        let first = replay.replay().unwrap();
        let second = replay.replay().unwrap();

        assert_eq!(first, second);
        assert_eq!(first.core.events, 11);
        assert_eq!(first.tiered.requests, 2);
        assert_eq!(first.prefix_frontiers.len(), 2);
    }

