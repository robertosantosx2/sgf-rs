//! Paired CoRE event and APP residency replay for deterministic synthetic workloads.
//!
//! Paired deterministic CoRE and APP replay, including prompt-event translation.
//!
//! The event adapter forwards prompt observations into the APP policy model. CoRE continues
//! to validate replica lifecycle; the adapter does not move physical tensors or allocations.

use std::collections::{BTreeMap, BTreeSet};

use crate::core_app_replica_lifecycle::{
    CoreReplicaLifecycleKind, CoreReplicaLifecycleOperation,
};
use crate::core_app_residency::CoreResidencySnapshot;
use crate::core_app_residency_state::{
    CoreReplicaResidencyError, CoreReplicaResidencyState,
};
use crate::core_replay::CoreReplayTrace;
use crate::tiered::{TieredAccessError, TieredCache, TieredConfig, TieredMetrics};
use sgf_cache::{
    EventEnvelope, EventReplayError, EventReplayMetrics, LogicalBlockId, ReplicaLocation,
    RuntimeEvent, RuntimeEventProcessor,
};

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

/// Failure while validating CoRE events or forwarding prompts into APP.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CoreAppEventError {
    /// CoRE rejected an event or directory transition.
    Core(EventReplayError),
    /// APP rejected the per-session request ordering.
    App(TieredAccessError),
    /// The unified APP residency projection rejected a snapshot or lifecycle event.
    Residency(CoreReplicaResidencyError),
    /// A snapshot could not be captured from the active CoRE runtime.
    Observation(crate::core_app_residency::CoreResidencyObservationError),
    /// A validated CoRE transfer event had no matching adapter-side transfer ticket.
    AdapterInvariant,
}

impl std::fmt::Display for CoreAppEventError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Core(error) => write!(formatter, "CoRE event replay failed: {error}"),
            Self::App(error) => write!(formatter, "APP event adaptation failed: {error}"),
            Self::Residency(error) => write!(formatter, "APP residency projection failed: {error}"),
            Self::Observation(error) => write!(formatter, "CoRE residency snapshot failed: {error}"),
            Self::AdapterInvariant => {
                formatter.write_str("validated CoRE transfer has no adapter-side ticket")
            }
        }
    }
}

impl std::error::Error for CoreAppEventError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Core(error) => Some(error),
            Self::App(error) => Some(error),
            Self::Residency(error) => Some(error),
            Self::Observation(error) => Some(error),
            Self::AdapterInvariant => None,
        }
    }
}

/// Final unified CoRE-to-APP residency projection and adapter activity.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CoreAppResidencyMetrics {
    /// Active arena generation, or absent after runtime shutdown.
    pub generation: Option<u64>,
    /// Latest sequence accepted by the unified projection.
    pub last_sequence: Option<u64>,
    /// Number of logical blocks with at least one projected replica.
    pub logical_blocks: usize,
    /// Number of projected physical replicas.
    pub physical_replicas: usize,
    /// Number of authoritative snapshots reconciled at prompt observations.
    pub snapshots_reconciled: u64,
    /// Number of committed physical lifecycle events applied to the projection.
    pub lifecycle_events_applied: u64,
}

/// Output from translating a CoRE event stream into APP request observations.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CoreAppEventMetrics {
    /// CoRE validation and directory metrics.
    pub core: EventReplayMetrics,
    /// APP-aware tiered residency metrics.
    pub tiered: TieredMetrics,
    /// Reusable prefix frontier for each observed prompt, in event order.
    pub prefix_frontiers: Vec<usize>,
    /// Final local-HBM and host occupancy.
    pub final_occupancy: (usize, usize),
    /// Unified metadata-only CoRE residency projection.
    pub residency: CoreAppResidencyMetrics,
}

/// Deterministic event adapter from validated CoRE prompt observations to APP requests.
///
/// CoRE remains authoritative for replica lifecycle. Only PromptObserved is translated
/// into an APP request; transfer events are validated but never treated as completed
/// physical APP tier movements.
#[derive(Clone, Copy, Debug)]
pub struct CoreAppEventAdapter {
    /// APP instance that receives prompts in this single-instance adapter.
    pub instance: u32,
    /// APP local and host capacity and abstract transfer costs.
    pub tiered_config: TieredConfig,
}

impl CoreAppEventAdapter {
    /// Validates and replays events while forwarding prompt observations to APP.
    ///
    /// Logical block and session identifiers are mapped consistently for this replay.
    ///
    /// # Errors
    ///
    /// Returns the first CoRE event validation or directory transition error.
    pub fn replay(
        &self,
        events: &[EventEnvelope],
    ) -> Result<CoreAppEventMetrics, CoreAppEventError> {
        let mut processor = RuntimeEventProcessor::new();
        let mut tiered = TieredCache::new(self.tiered_config);
        let mut residency = CoreReplicaResidencyState::new();
        let mut block_ids = BTreeMap::<LogicalBlockId, u64>::new();
        let mut session_ids = BTreeMap::<String, u64>::new();
        let mut known_blocks = BTreeSet::<LogicalBlockId>::new();
        let mut pending_transfers =
            BTreeMap::<u64, (LogicalBlockId, ReplicaLocation)>::new();
        let mut next_block_id = 1_u64;
        let mut next_session_id = 1_u64;
        let mut prefix_frontiers = Vec::new();
        let mut snapshots_reconciled = 0_u64;
        let mut lifecycle_events_applied = 0_u64;

        for envelope in events {
            processor.apply(envelope).map_err(CoreAppEventError::Core)?;

            match &envelope.event {
                RuntimeEvent::ReplicaPublished { block, location } => {
                    known_blocks.insert(*block);
                    residency
                        .apply_event(&CoreReplicaLifecycleOperation {
                            arena_generation: envelope.arena_generation,
                            sequence: envelope.sequence,
                            block: *block,
                            location: location.clone(),
                            kind: CoreReplicaLifecycleKind::Publish,
                        })
                        .map_err(CoreAppEventError::Residency)?;
                    lifecycle_events_applied = lifecycle_events_applied.saturating_add(1);
                }
                RuntimeEvent::TransferStarted {
                    transfer_id,
                    block,
                    destination,
                    ..
                } => {
                    known_blocks.insert(*block);
                    pending_transfers.insert(*transfer_id, (*block, destination.clone()));
                }
                RuntimeEvent::TransferCommitted { transfer_id, .. } => {
                    let (block, destination) = pending_transfers
                        .remove(transfer_id)
                        .ok_or(CoreAppEventError::AdapterInvariant)?;
                    residency
                        .apply_event(&CoreReplicaLifecycleOperation {
                            arena_generation: envelope.arena_generation,
                            sequence: envelope.sequence,
                            block,
                            location: destination,
                            kind: CoreReplicaLifecycleKind::Publish,
                        })
                        .map_err(CoreAppEventError::Residency)?;
                    lifecycle_events_applied = lifecycle_events_applied.saturating_add(1);
                }
                RuntimeEvent::TransferAborted { transfer_id } => {
                    pending_transfers
                        .remove(transfer_id)
                        .ok_or(CoreAppEventError::AdapterInvariant)?;
                }
                RuntimeEvent::EvictionCommitted { block, location } => {
                    known_blocks.insert(*block);
                    residency
                        .apply_event(&CoreReplicaLifecycleOperation {
                            arena_generation: envelope.arena_generation,
                            sequence: envelope.sequence,
                            block: *block,
                            location: location.clone(),
                            kind: CoreReplicaLifecycleKind::Retire,
                        })
                        .map_err(CoreAppEventError::Residency)?;
                    lifecycle_events_applied = lifecycle_events_applied.saturating_add(1);
                }
                RuntimeEvent::RuntimeStopped => {
                    residency.reset();
                    known_blocks.clear();
                    pending_transfers.clear();
                }
                _ => {}
            }

            if let RuntimeEvent::PromptObserved {
                session_id,
                request_sequence,
                blocks,
            } = &envelope.event
            {
                for block in blocks {
                    known_blocks.insert(*block);
                }
                let coverage = known_blocks.iter().copied().collect::<Vec<_>>();
                let snapshot = CoreResidencySnapshot::capture(&processor, &coverage)
                    .map_err(CoreAppEventError::Observation)?;
                residency
                    .reconcile_snapshot(&snapshot)
                    .map_err(CoreAppEventError::Residency)?;
                snapshots_reconciled = snapshots_reconciled.saturating_add(1);

                let session = *session_ids.entry(session_id.clone()).or_insert_with(|| {
                    let assigned = next_session_id;
                    next_session_id = next_session_id.saturating_add(1);
                    assigned
                });
                let mut prompt = Vec::with_capacity(blocks.len());
                for block in blocks {
                    let identity = *block_ids.entry(*block).or_insert_with(|| {
                        let assigned = next_block_id;
                        next_block_id = next_block_id.saturating_add(1);
                        assigned
                    });
                    prompt.push(identity);
                }
                let frontier = tiered
                    .access_agentic_ordered(
                        self.instance,
                        session,
                        *request_sequence,
                        envelope.sequence,
                        &prompt,
                    )
                    .map_err(CoreAppEventError::App)?;
                prefix_frontiers.push(frontier);
            }
        }

        Ok(CoreAppEventMetrics {
            core: processor.metrics(),
            tiered: tiered.metrics(),
            prefix_frontiers,
            final_occupancy: tiered.occupancy(),
            residency: CoreAppResidencyMetrics {
                generation: residency.generation(),
                last_sequence: residency.last_sequence(),
                logical_blocks: residency.logical_blocks(),
                physical_replicas: residency.physical_replicas(),
                snapshots_reconciled,
                lifecycle_events_applied,
            },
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
    #[test]
    fn event_adapter_forwards_prompt_observations_with_stable_identity() {
        let mut trace = synthetic_transfer_trace();
        let block = match &trace.events[2].event {
            RuntimeEvent::PromptObserved { blocks, .. } => blocks[0],
            _ => unreachable!(),
        };
        trace.events.insert(
            3,
            EventEnvelope::new(
                4,
                9,
                RuntimeEvent::PromptObserved {
                    session_id: "session-1".into(),
                    request_sequence: 2,
                    blocks: vec![block],
                },
            ),
        );
        for event in trace.events.iter_mut().skip(4) {
            event.sequence += 1;
        }
        let result = CoreAppEventAdapter {
            instance: 0,
            tiered_config: TieredConfig {
                local_capacity_blocks: 2,
                host_capacity_blocks: 4,
                peer_cost: 3,
                host_cost: 8,
                recompute_cost: 20,
            },
        }
        .replay(&trace.events)
        .unwrap();

        assert_eq!(result.core.prompts, 2);
        assert_eq!(result.tiered.requests, 2);
        assert_eq!(result.prefix_frontiers, vec![0, 1]);
    }
    #[test]
    fn event_adapter_rejects_non_monotonic_session_request_before_returning_metrics() {
        let mut trace = synthetic_transfer_trace();
        let duplicate_prompt = trace.events[2].event.clone();
        trace
            .events
            .insert(10, EventEnvelope::new(11, 9, duplicate_prompt));
        trace.events[11].sequence = 12;

        let result = CoreAppEventAdapter {
            instance: 0,
            tiered_config: TieredConfig {
                local_capacity_blocks: 2,
                host_capacity_blocks: 4,
                peer_cost: 3,
                host_cost: 8,
                recompute_cost: 20,
            },
        }
        .replay(&trace.events);

        assert!(matches!(
            result,
            Err(CoreAppEventError::App(
                TieredAccessError::NonMonotonicRequest {
                    session: 1,
                    previous: 1,
                    observed: 1,
                }
            ))
        ));
    }

    #[test]
    fn event_adapter_composes_snapshot_and_committed_lifecycle_residency() {
        let trace = synthetic_transfer_trace();
        let result = CoreAppEventAdapter {
            instance: 0,
            tiered_config: TieredConfig {
                local_capacity_blocks: 2,
                host_capacity_blocks: 4,
                peer_cost: 3,
                host_cost: 8,
                recompute_cost: 20,
            },
        }
        .replay(&trace.events)
        .unwrap();

        assert_eq!(result.residency.generation, Some(9));
        assert_eq!(result.residency.last_sequence, Some(10));
        assert_eq!(result.residency.logical_blocks, 1);
        assert_eq!(result.residency.physical_replicas, 1);
        assert_eq!(result.residency.snapshots_reconciled, 1);
        assert_eq!(result.residency.lifecycle_events_applied, 3);
    }

    #[test]
    fn aborted_transfer_never_publishes_its_destination_replica() {
        let mut trace = synthetic_transfer_trace();
        trace.events[6].event = RuntimeEvent::TransferAborted { transfer_id: 1 };
        let result = CoreAppEventAdapter {
            instance: 0,
            tiered_config: TieredConfig {
                local_capacity_blocks: 2,
                host_capacity_blocks: 4,
                peer_cost: 3,
                host_cost: 8,
                recompute_cost: 20,
            },
        }
        .replay(&trace.events)
        .unwrap();

        assert_eq!(result.core.transfers_aborted, 1);
        assert_eq!(result.residency.logical_blocks, 0);
        assert_eq!(result.residency.physical_replicas, 0);
        assert_eq!(result.residency.lifecycle_events_applied, 2);
    }

    #[test]
    fn runtime_shutdown_invalidates_unified_residency_handles() {
        let mut trace = synthetic_transfer_trace();
        trace.events.push(EventEnvelope::new(
            12,
            9,
            RuntimeEvent::RuntimeStopped,
        ));
        let result = CoreAppEventAdapter {
            instance: 0,
            tiered_config: TieredConfig {
                local_capacity_blocks: 2,
                host_capacity_blocks: 4,
                peer_cost: 3,
                host_cost: 8,
                recompute_cost: 20,
            },
        }
        .replay(&trace.events)
        .unwrap();

        assert_eq!(result.residency.generation, None);
        assert_eq!(result.residency.last_sequence, None);
        assert_eq!(result.residency.logical_blocks, 0);
        assert_eq!(result.residency.physical_replicas, 0);
    }
}
