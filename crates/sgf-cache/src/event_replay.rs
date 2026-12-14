//! Deterministic replay of engine lifecycle events into the CoRE directory model.
//!
//! This processor is a single-threaded contract test harness. It is not a distributed
//! directory, runtime transport, physical allocator, or concurrency implementation.

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    EventEnvelope, EventError, LogicalBlockId, ReplicaLocation, ResidencyDirectory, RuntimeEvent,
    TransferTxn,
};

/// Errors returned while replaying an engine event stream.
#[must_use]
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EventReplayError {
    /// Event envelope failed protocol, ordering, or generation validation.
    InvalidEnvelope(EventError),
    /// Runtime manifest is incomplete or disagrees with the envelope generation.
    InvalidManifest,
    /// A runtime was started before the previous runtime stopped.
    RuntimeAlreadyStarted,
    /// An event references a session that is not open.
    UnknownSession,
    /// A session identifier is already open.
    DuplicateSession,
    /// An event references a replica that is not registered.
    UnknownReplica,
    /// A physical replica belongs to a different arena generation.
    StaleReplicaGeneration,
    /// A pin release has no matching acquired pin.
    UnknownPin,
    /// An eviction proposal targets a pinned replica.
    PinnedReplica,
    /// A transfer identifier is already active.
    DuplicateTransfer,
    /// A transfer identifier is not active.
    UnknownTransfer,
    /// Transfer state or generation did not satisfy the CoRE contract.
    TransferRejected,
    /// Engine-confirmed eviction could not remove the requested replica.
    EvictionRejected,
    /// Runtime shutdown was requested while sessions, pins, or transfers remain active.
    RuntimeBusy,
}

impl std::fmt::Display for EventReplayError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let message = match self {
            Self::InvalidEnvelope(error) => {
                return write!(formatter, "invalid event envelope: {error}");
            }
            Self::InvalidManifest => {
                "runtime manifest is invalid or has a different arena generation"
            }
            Self::RuntimeAlreadyStarted => "runtime is already started",
            Self::UnknownSession => "event references an unknown session",
            Self::DuplicateSession => "session identifier is already open",
            Self::UnknownReplica => "event references an unknown replica",
            Self::StaleReplicaGeneration => "replica belongs to a different arena generation",
            Self::UnknownPin => "pin release has no matching acquired pin",
            Self::PinnedReplica => "pinned replica cannot be selected for eviction",
            Self::DuplicateTransfer => "transfer identifier is already active",
            Self::UnknownTransfer => "transfer identifier is not active",
            Self::TransferRejected => {
                "transfer violates the source-pinned generation-fenced contract"
            }
            Self::EvictionRejected => "engine-confirmed eviction could not remove the replica",
            Self::RuntimeBusy => {
                "runtime cannot stop while sessions, pins, or transfers remain active"
            }
        };
        formatter.write_str(message)
    }
}

impl std::error::Error for EventReplayError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidEnvelope(error) => Some(error),
            _ => None,
        }
    }
}

/// Snapshot of event-replay counters and currently active state.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct EventReplayMetrics {
    /// Number of successfully applied events.
    pub events: u64,
    /// Number of observed prompts.
    pub prompts: u64,
    /// Number of transfers started.
    pub transfers_started: u64,
    /// Number of transfers committed.
    pub transfers_committed: u64,
    /// Number of transfers aborted.
    pub transfers_aborted: u64,
    /// Number of advisory eviction proposals.
    pub eviction_proposals: u64,
    /// Number of engine-confirmed physical evictions.
    pub evictions_committed: u64,
    /// Number of currently reachable logical blocks.
    pub logical_blocks: usize,
    /// Number of currently open sessions.
    pub active_sessions: usize,
    /// Number of currently active transfers.
    pub active_transfers: usize,
    /// Number of currently held replica pins, including nested pins.
    pub active_pins: u64,
}

impl EventReplayMetrics {
    /// Creates an empty metrics snapshot.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

/// Single-threaded event processor for the in-memory CoRE directory contract.
#[derive(Debug, Default)]
pub struct RuntimeEventProcessor {
    generation: Option<u64>,
    last_sequence: u64,
    directory: ResidencyDirectory,
    sessions: BTreeSet<String>,
    transfers: BTreeMap<u64, (LogicalBlockId, TransferTxn)>,
    pins: BTreeMap<(LogicalBlockId, ReplicaLocation), u32>,
    counters: EventReplayMetrics,
}

impl RuntimeEventProcessor {
    /// Creates an empty event processor.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies one event after validating protocol version, ordering and arena generation.
    ///
    /// An error leaves the event sequence and counters unchanged. Events that mutate the
    /// directory validate their preconditions before committing the corresponding operation.
    ///
    /// # Errors
    ///
    /// Returns EventReplayError for invalid envelopes, unknown state, stale transfers,
    /// pinned eviction candidates, or unsafe runtime shutdown.
    pub fn apply(&mut self, envelope: &EventEnvelope) -> Result<(), EventReplayError> {
        envelope
            .validate(self.generation, self.last_sequence)
            .map_err(EventReplayError::InvalidEnvelope)?;

        if let Some(location) = event_replica_location(&envelope.event)
            && location_generation(location) != envelope.arena_generation
        {
            return Err(EventReplayError::StaleReplicaGeneration);
        }

        match &envelope.event {
            RuntimeEvent::RuntimeStarted { manifest } => {
                if self.generation.is_some() {
                    return Err(EventReplayError::RuntimeAlreadyStarted);
                }
                if manifest.arena_generation != envelope.arena_generation
                    || manifest.canonical_bytes().is_err()
                {
                    return Err(EventReplayError::InvalidManifest);
                }
                self.generation = Some(envelope.arena_generation);
            }
            RuntimeEvent::SessionOpened { session_id } => {
                if !self.sessions.insert(session_id.clone()) {
                    return Err(EventReplayError::DuplicateSession);
                }
            }
            RuntimeEvent::PromptObserved { session_id, .. } => {
                if !self.sessions.contains(session_id) {
                    return Err(EventReplayError::UnknownSession);
                }
                self.counters.prompts = self.counters.prompts.saturating_add(1);
            }
            RuntimeEvent::ReplicaPublished { block, location } => {
                self.directory.register(*block, location.clone());
            }
            RuntimeEvent::PinAcquired { block, location } => {
                let key = (*block, location.clone());
                let next = self
                    .pins
                    .get(&key)
                    .copied()
                    .unwrap_or(0)
                    .checked_add(1)
                    .ok_or(EventReplayError::UnknownPin)?;
                if !self.directory.pin(*block, location.clone()) {
                    return Err(EventReplayError::UnknownReplica);
                }
                self.pins.insert(key, next);
            }
            RuntimeEvent::PinReleased { block, location } => {
                let key = (*block, location.clone());
                let count = self
                    .pins
                    .get(&key)
                    .copied()
                    .ok_or(EventReplayError::UnknownPin)?;
                if !self.directory.unpin(block, location) {
                    return Err(EventReplayError::UnknownPin);
                }
                if count == 1 {
                    self.pins.remove(&key);
                } else {
                    self.pins.insert(key, count - 1);
                }
            }
            RuntimeEvent::TransferStarted {
                transfer_id,
                block,
                source,
                destination,
                generation,
            } => {
                if self.transfers.contains_key(transfer_id) {
                    return Err(EventReplayError::DuplicateTransfer);
                }
                let source_is_registered = self
                    .directory
                    .get(block)
                    .is_some_and(|entry| entry.replicas().any(|replica| replica == source));
                let destination_is_registered = self
                    .directory
                    .get(block)
                    .is_some_and(|entry| {
                        entry.replicas().any(|replica| replica == destination)
                    });
                if source == destination
                    || destination_is_registered
                    || !source_is_registered
                    || !self.pins.contains_key(&(*block, source.clone()))
                    || location_generation(source) != *generation
                    || location_generation(destination) != *generation
                    || *generation != envelope.arena_generation
                {
                    return Err(EventReplayError::TransferRejected);
                }
                self.transfers.insert(
                    *transfer_id,
                    (
                        *block,
                        TransferTxn::begin(source.clone(), destination.clone(), *generation),
                    ),
                );
                self.counters.transfers_started = self.counters.transfers_started.saturating_add(1);
            }
            RuntimeEvent::TransferCommitted {
                transfer_id,
                observed_generation,
            } => {
                let (block, transfer) = self
                    .transfers
                    .get_mut(transfer_id)
                    .ok_or(EventReplayError::UnknownTransfer)?;
                if !transfer.commit_to_directory(*observed_generation, *block, &mut self.directory)
                {
                    return Err(EventReplayError::TransferRejected);
                }
                self.transfers.remove(transfer_id);
                self.counters.transfers_committed =
                    self.counters.transfers_committed.saturating_add(1);
            }
            RuntimeEvent::TransferAborted { transfer_id } => {
                let (_, transfer) = self
                    .transfers
                    .get_mut(transfer_id)
                    .ok_or(EventReplayError::UnknownTransfer)?;
                if !transfer.abort() {
                    return Err(EventReplayError::TransferRejected);
                }
                self.transfers.remove(transfer_id);
                self.counters.transfers_aborted = self.counters.transfers_aborted.saturating_add(1);
            }
            RuntimeEvent::EvictionProposed { block, location } => {
                let registered = self
                    .directory
                    .get(block)
                    .is_some_and(|entry| entry.replicas().any(|replica| replica == location));
                if !registered {
                    return Err(EventReplayError::UnknownReplica);
                }
                if self.pins.contains_key(&(*block, location.clone())) {
                    return Err(EventReplayError::PinnedReplica);
                }
                self.counters.eviction_proposals =
                    self.counters.eviction_proposals.saturating_add(1);
            }
            RuntimeEvent::EvictionCommitted { block, location } => {
                if !self.directory.evict_unpinned_replica(block, location) {
                    return Err(EventReplayError::EvictionRejected);
                }
                self.counters.evictions_committed =
                    self.counters.evictions_committed.saturating_add(1);
            }
            RuntimeEvent::SessionClosed { session_id } => {
                if !self.sessions.remove(session_id) {
                    return Err(EventReplayError::UnknownSession);
                }
            }
            RuntimeEvent::RuntimeStopped => {
                if !self.sessions.is_empty() || !self.transfers.is_empty() || !self.pins.is_empty()
                {
                    return Err(EventReplayError::RuntimeBusy);
                }
                self.directory = ResidencyDirectory::default();
                self.generation = None;
                self.last_sequence = 0;
                self.counters.events = self.counters.events.saturating_add(1);
                self.refresh_live_metrics();
                return Ok(());
            }
        }

        self.last_sequence = envelope.sequence;
        self.counters.events = self.counters.events.saturating_add(1);
        self.refresh_live_metrics();
        Ok(())
    }

    /// Returns the current counters and live-state snapshot.
    #[must_use]
    pub fn metrics(&self) -> EventReplayMetrics {
        self.counters
    }

    /// Returns the active arena generation, if a runtime is started.
    #[must_use]
    pub const fn generation(&self) -> Option<u64> {
        self.generation
    }

    /// Returns whether a logical block currently has a registered physical replica.
    #[must_use]
    pub fn contains_replica(&self, block: &LogicalBlockId, location: &ReplicaLocation) -> bool {
        self.directory
            .get(block)
            .is_some_and(|entry| entry.replicas().any(|replica| replica == location))
    }

    fn refresh_live_metrics(&mut self) {
        self.counters.logical_blocks = self.directory.logical_blocks();
        self.counters.active_sessions = self.sessions.len();
        self.counters.active_transfers = self.transfers.len();
        self.counters.active_pins = self.pins.values().map(|count| u64::from(*count)).sum();
    }
}

fn event_replica_location(event: &RuntimeEvent) -> Option<&ReplicaLocation> {
    match event {
        RuntimeEvent::ReplicaPublished { location, .. }
        | RuntimeEvent::PinAcquired { location, .. }
        | RuntimeEvent::PinReleased { location, .. }
        | RuntimeEvent::EvictionProposed { location, .. }
        | RuntimeEvent::EvictionCommitted { location, .. } => Some(location),
        RuntimeEvent::TransferStarted { source, .. } => Some(source),
        _ => None,
    }
}

fn location_generation(location: &ReplicaLocation) -> u64 {
    match location {
        ReplicaLocation::InstanceHbm { generation, .. }
        | ReplicaLocation::Host { generation, .. } => *generation,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Digest, NamespaceDigest, Parallelism};

    fn manifest() -> crate::CompatibilityManifest {
        crate::CompatibilityManifest {
            engine: "test-engine".into(),
            runtime_abi: "event-v1".into(),
            runtime_build: "build-1".into(),
            model_fingerprint: "model".into(),
            model_config_fingerprint: "config".into(),
            tokenizer_fingerprint: "tokenizer".into(),
            template_fingerprint: "template".into(),
            execution_fingerprint: "default".into(),
            layer_layout_fingerprint: "layers".into(),
            kv_dtype: "bf16".into(),
            kv_layout: "paged".into(),
            kv_strides: vec![1],
            block_tokens: 16,
            head_geometry_fingerprint: "gqa".into(),
            rope_fingerprint: "rope".into(),
            attention_semantics_fingerprint: "causal".into(),
            multimodal_fingerprint: "none".into(),
            backend_fingerprint: "cpu".into(),
            tenant_scope: "tenant-a".into(),
            arena_generation: 9,
            parallelism: Parallelism {
                tensor: 1,
                pipeline: 1,
                data: 1,
                tensor_rank: 0,
                pipeline_rank: 0,
                data_rank: 0,
            },
        }
    }

    fn block() -> LogicalBlockId {
        LogicalBlockId {
            namespace: NamespaceDigest(Digest([1; 32])),
            prefix_digest: Digest([2; 32]),
        }
    }

    fn host(generation: u64) -> ReplicaLocation {
        ReplicaLocation::Host {
            object: 7,
            generation,
        }
    }

    fn hbm(generation: u64) -> ReplicaLocation {
        ReplicaLocation::InstanceHbm {
            instance: 0,
            allocation: 8,
            generation,
        }
    }

    fn event(sequence: u64, event: RuntimeEvent) -> EventEnvelope {
        EventEnvelope::new(sequence, 9, event)
    }

    fn started(processor: &mut RuntimeEventProcessor) {
        processor
            .apply(&event(
                1,
                RuntimeEvent::RuntimeStarted {
                    manifest: manifest(),
                },
            ))
            .unwrap();
    }

    #[test]
    fn replay_commits_destination_before_source_eviction() {
        let mut processor = RuntimeEventProcessor::default();
        started(&mut processor);
        let id = block();
        let source = host(9);
        let destination = hbm(9);

        processor
            .apply(&event(
                2,
                RuntimeEvent::ReplicaPublished {
                    block: id,
                    location: source.clone(),
                },
            ))
            .unwrap();
        processor
            .apply(&event(
                3,
                RuntimeEvent::PinAcquired {
                    block: id,
                    location: source.clone(),
                },
            ))
            .unwrap();
        processor
            .apply(&event(
                4,
                RuntimeEvent::TransferStarted {
                    transfer_id: 1,
                    block: id,
                    source: source.clone(),
                    destination: destination.clone(),
                    generation: 9,
                },
            ))
            .unwrap();
        processor
            .apply(&event(
                5,
                RuntimeEvent::TransferCommitted {
                    transfer_id: 1,
                    observed_generation: 9,
                },
            ))
            .unwrap();

        assert!(processor.contains_replica(&id, &source));
        assert!(processor.contains_replica(&id, &destination));
        processor
            .apply(&event(
                6,
                RuntimeEvent::PinReleased {
                    block: id,
                    location: source.clone(),
                },
            ))
            .unwrap();
        processor
            .apply(&event(
                7,
                RuntimeEvent::EvictionProposed {
                    block: id,
                    location: source.clone(),
                },
            ))
            .unwrap();
        processor
            .apply(&event(
                8,
                RuntimeEvent::EvictionCommitted {
                    block: id,
                    location: source.clone(),
                },
            ))
            .unwrap();

        assert!(!processor.contains_replica(&id, &source));
        assert!(processor.contains_replica(&id, &destination));
        let metrics = processor.metrics();
        assert_eq!(metrics.transfers_committed, 1);
        assert_eq!(metrics.evictions_committed, 1);
        assert_eq!(metrics.logical_blocks, 1);
    }

    #[test]
    fn aborted_transfer_preserves_the_pinned_source() {
        let mut processor = RuntimeEventProcessor::default();
        started(&mut processor);
        let id = block();
        let source = host(9);
        let destination = hbm(9);
        processor
            .apply(&event(
                2,
                RuntimeEvent::ReplicaPublished {
                    block: id,
                    location: source.clone(),
                },
            ))
            .unwrap();
        processor
            .apply(&event(
                3,
                RuntimeEvent::PinAcquired {
                    block: id,
                    location: source.clone(),
                },
            ))
            .unwrap();
        processor
            .apply(&event(
                4,
                RuntimeEvent::TransferStarted {
                    transfer_id: 2,
                    block: id,
                    source: source.clone(),
                    destination: destination.clone(),
                    generation: 9,
                },
            ))
            .unwrap();
        processor
            .apply(&event(5, RuntimeEvent::TransferAborted { transfer_id: 2 }))
            .unwrap();

        assert!(processor.contains_replica(&id, &source));
        assert!(!processor.contains_replica(&id, &destination));
        assert_eq!(processor.metrics().transfers_aborted, 1);
    }

    #[test]
    fn stale_or_duplicate_events_do_not_advance_the_stream() {
        let mut processor = RuntimeEventProcessor::default();
        started(&mut processor);
        let id = block();
        let location = host(9);
        let publish = event(
            2,
            RuntimeEvent::ReplicaPublished {
                block: id,
                location: location.clone(),
            },
        );
        processor.apply(&publish).unwrap();
        assert_eq!(
            processor.apply(&publish),
            Err(EventReplayError::InvalidEnvelope(
                EventError::NonMonotonicSequence
            ))
        );
        assert!(processor.contains_replica(&id, &location));
        assert_eq!(processor.metrics().events, 2);
    }

    #[test]
    fn pinned_replicas_cannot_be_proposed_for_eviction() {
        let mut processor = RuntimeEventProcessor::default();
        started(&mut processor);
        let id = block();
        let location = host(9);
        processor
            .apply(&event(
                2,
                RuntimeEvent::ReplicaPublished {
                    block: id,
                    location: location.clone(),
                },
            ))
            .unwrap();
        processor
            .apply(&event(
                3,
                RuntimeEvent::PinAcquired {
                    block: id,
                    location: location.clone(),
                },
            ))
            .unwrap();
        assert_eq!(
            processor.apply(&event(
                4,
                RuntimeEvent::EvictionProposed {
                    block: id,
                    location: location.clone(),
                }
            )),
            Err(EventReplayError::PinnedReplica)
        );
        assert!(processor.contains_replica(&id, &location));
        assert_eq!(processor.metrics().events, 3);
    }

    #[test]
    fn stale_replica_generations_are_rejected_before_directory_or_sequence_mutation() {
        let mut processor = RuntimeEventProcessor::default();
        started(&mut processor);
        let id = block();
        let stale = host(8);

        assert_eq!(
            processor.apply(&event(
                2,
                RuntimeEvent::ReplicaPublished {
                    block: id,
                    location: stale.clone(),
                },
            )),
            Err(EventReplayError::StaleReplicaGeneration)
        );
        assert!(!processor.contains_replica(&id, &stale));
        assert_eq!(processor.metrics().events, 1);

        let current = host(9);
        processor
            .apply(&event(
                2,
                RuntimeEvent::ReplicaPublished {
                    block: id,
                    location: current.clone(),
                },
            ))
            .unwrap();
        assert_eq!(
            processor.apply(&event(
                3,
                RuntimeEvent::PinAcquired {
                    block: id,
                    location: stale,
                },
            )),
            Err(EventReplayError::StaleReplicaGeneration)
        );
        assert_eq!(processor.metrics().events, 2);
        assert_eq!(processor.metrics().active_pins, 0);
    }

    #[test]
    fn stopped_runtime_can_restart_with_a_fresh_generation_and_sequence() {
        let mut processor = RuntimeEventProcessor::default();
        started(&mut processor);
        processor
            .apply(&event(
                2,
                RuntimeEvent::SessionOpened {
                    session_id: "session-1".into(),
                },
            ))
            .unwrap();
        processor
            .apply(&event(
                3,
                RuntimeEvent::SessionClosed {
                    session_id: "session-1".into(),
                },
            ))
            .unwrap();
        processor
            .apply(&event(4, RuntimeEvent::RuntimeStopped))
            .unwrap();

        assert_eq!(processor.generation(), None);
        assert_eq!(processor.metrics().logical_blocks, 0);
        assert_eq!(processor.metrics().active_sessions, 0);

        let mut next_manifest = manifest();
        next_manifest.arena_generation = 10;
        processor
            .apply(&EventEnvelope::new(
                1,
                10,
                RuntimeEvent::RuntimeStarted {
                    manifest: next_manifest,
                },
            ))
            .unwrap();
        assert_eq!(processor.generation(), Some(10));

        assert_eq!(
            processor.apply(&event(2, RuntimeEvent::RuntimeStopped)),
            Err(EventReplayError::InvalidEnvelope(
                EventError::StaleArenaGeneration
            ))
        );
        processor
            .apply(&EventEnvelope::new(
                2,
                10,
                RuntimeEvent::SessionOpened {
                    session_id: "session-2".into(),
                },
            ))
            .unwrap();
        assert_eq!(processor.metrics().active_sessions, 1);
    }

    #[test]
    fn shutdown_requires_sessions_pins_and_transfers_to_be_drained() {
        let mut processor = RuntimeEventProcessor::default();
        started(&mut processor);
        let id = block();
        let location = host(9);
        processor
            .apply(&event(
                2,
                RuntimeEvent::ReplicaPublished {
                    block: id,
                    location: location.clone(),
                },
            ))
            .unwrap();
        processor
            .apply(&event(
                3,
                RuntimeEvent::PinAcquired {
                    block: id,
                    location: location.clone(),
                },
            ))
            .unwrap();
        assert_eq!(
            processor.apply(&event(4, RuntimeEvent::RuntimeStopped)),
            Err(EventReplayError::RuntimeBusy)
        );
        assert_eq!(processor.generation(), Some(9));
        assert_eq!(processor.metrics().events, 3);
    }
    #[test]
    fn transfer_rejects_source_alias_and_preexisting_destination() {
        let trace = crate::core_replay::synthetic_transfer_trace();
        let mut processor = RuntimeEventProcessor::new();
        for event in trace.events.iter().take(5) {
            processor.apply(event).unwrap();
        }

        let mut alias = trace.events[5].clone();
        if let RuntimeEvent::TransferStarted {
            source,
            destination,
            ..
        } = &mut alias.event
        {
            *destination = source.clone();
        }
        assert_eq!(
            processor.apply(&alias),
            Err(EventReplayError::TransferRejected)
        );
        assert_eq!(processor.metrics().transfers_started, 0);

        let (block, source, destination, generation) = match &trace.events[5].event {
            RuntimeEvent::TransferStarted {
                block,
                source,
                destination,
                generation,
                ..
            } => (*block, source.clone(), destination.clone(), *generation),
            _ => unreachable!(),
        };
        let destination_published = EventEnvelope::new(
            6,
            generation,
            RuntimeEvent::ReplicaPublished {
                block,
                location: destination.clone(),
            },
        );
        processor.apply(&destination_published).unwrap();
        let duplicate_transfer = EventEnvelope::new(
            7,
            generation,
            RuntimeEvent::TransferStarted {
                transfer_id: 2,
                block,
                source,
                destination,
                generation,
            },
        );
        assert_eq!(
            processor.apply(&duplicate_transfer),
            Err(EventReplayError::TransferRejected)
        );
        assert_eq!(processor.metrics().transfers_started, 0);
    }
}
