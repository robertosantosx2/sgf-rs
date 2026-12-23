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
    /// A proposal identifier has already been used in this runtime generation.
    DuplicateProposal,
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
            Self::DuplicateProposal => "eviction proposal identifier was already used",
            Self::DuplicateTransfer => "transfer identifier is already active",
            Self::UnknownTransfer => "transfer identifier is not active",
            Self::TransferRejected => {
                "transfer violates the source-pinned generation-fenced contract"
            }
            Self::EvictionRejected => "engine-confirmed eviction could not remove the replica",
            Self::RuntimeBusy => {
                "runtime cannot stop while sessions, pins, transfers, or accepted eviction proposals remain active"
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

/// Exact APP eviction request received by the CoRE event processor.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CorrelatedEvictionProposal {
    /// Caller-assigned correlation identifier; non-zero.
    pub proposal_id: u64,
    /// Generation observed by APP.
    pub observed_generation: u64,
    /// CoRE sequence observed by APP.
    pub observed_sequence: u64,
    /// Exact logical block identity.
    pub block: LogicalBlockId,
    /// Exact physical replica selected by APP.
    pub location: ReplicaLocation,
}

/// Correlated response emitted by the CoRE event processor.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CorrelatedEvictionResponse {
    /// Request passed current CoRE validation; physical work is not yet committed.
    Accepted {
        /// Correlation identifier of the accepted request.
        proposal_id: u64,
        /// Active arena generation at admission.
        generation: u64,
        /// CoRE sequence at admission.
        sequence: u64,
    },
    /// Exact target is currently pinned.
    RejectedPinned {
        /// Correlation identifier of the rejected request.
        proposal_id: u64,
        /// Active arena generation at rejection.
        generation: u64,
        /// CoRE sequence at rejection.
        sequence: u64,
    },
    /// Proposal generation or sequence is no longer current.
    RejectedStale {
        /// Correlation identifier of the stale request.
        proposal_id: u64,
        /// Current arena generation, if a runtime is active.
        current_generation: Option<u64>,
        /// Current CoRE sequence, if a runtime is active.
        current_sequence: Option<u64>,
    },
    /// Exact target was retired by the supplied authoritative event.
    Committed {
        /// Correlation identifier of the committed request.
        proposal_id: u64,
        /// Arena generation in which physical reclamation was committed.
        generation: u64,
        /// Authoritative event sequence confirming reclamation.
        sequence: u64,
        /// Exact logical block whose replica was reclaimed.
        block: LogicalBlockId,
        /// Exact physical replica generation reclaimed by the engine.
        location: ReplicaLocation,
    },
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
    pending_eviction_proposals: BTreeMap<u64, CorrelatedEvictionProposal>,
    eviction_responses: BTreeMap<u64, CorrelatedEvictionResponse>,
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
                    .is_some_and(|entry| entry.replicas().any(|replica| replica == destination));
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
            RuntimeEvent::EvictionProposalRequested {
                proposal_id,
                observed_sequence,
                block,
                location,
            } => {
                if self.eviction_responses.contains_key(proposal_id) {
                    return Err(EventReplayError::DuplicateProposal);
                }
                let proposal = CorrelatedEvictionProposal {
                    proposal_id: *proposal_id,
                    observed_generation: envelope.arena_generation,
                    observed_sequence: *observed_sequence,
                    block: *block,
                    location: location.clone(),
                };
                let response = if *observed_sequence != self.last_sequence
                    || location_generation(location) != envelope.arena_generation
                    || !self.contains_replica(block, location)
                {
                    CorrelatedEvictionResponse::RejectedStale {
                        proposal_id: *proposal_id,
                        current_generation: self.generation,
                        current_sequence: self.generation.map(|_| self.last_sequence),
                    }
                } else if self.pins.contains_key(&(*block, location.clone())) {
                    CorrelatedEvictionResponse::RejectedPinned {
                        proposal_id: *proposal_id,
                        generation: envelope.arena_generation,
                        sequence: self.last_sequence,
                    }
                } else {
                    self.pending_eviction_proposals
                        .insert(*proposal_id, proposal);
                    CorrelatedEvictionResponse::Accepted {
                        proposal_id: *proposal_id,
                        generation: envelope.arena_generation,
                        sequence: envelope.sequence,
                    }
                };
                self.eviction_responses.insert(*proposal_id, response);
                self.counters.eviction_proposals =
                    self.counters.eviction_proposals.saturating_add(1);
            }
            RuntimeEvent::EvictionCommitConfirmed {
                proposal_id,
                observed_sequence,
                block,
                location,
            } => {
                let proposal = self
                    .pending_eviction_proposals
                    .get(proposal_id)
                    .ok_or(EventReplayError::EvictionRejected)?;
                if proposal.observed_sequence != *observed_sequence
                    || proposal.observed_generation != envelope.arena_generation
                    || proposal.block != *block
                    || proposal.location != *location
                    || location_generation(location) != envelope.arena_generation
                {
                    return Err(EventReplayError::EvictionRejected);
                }
                if self.pins.contains_key(&(*block, location.clone())) {
                    self.eviction_responses.insert(
                        *proposal_id,
                        CorrelatedEvictionResponse::RejectedPinned {
                            proposal_id: *proposal_id,
                            generation: envelope.arena_generation,
                            sequence: self.last_sequence,
                        },
                    );
                    return Err(EventReplayError::PinnedReplica);
                }
                if !self.directory.evict_unpinned_replica(block, location) {
                    return Err(EventReplayError::EvictionRejected);
                }
                self.pending_eviction_proposals.remove(proposal_id);
                self.eviction_responses.insert(
                    *proposal_id,
                    CorrelatedEvictionResponse::Committed {
                        proposal_id: *proposal_id,
                        generation: envelope.arena_generation,
                        sequence: envelope.sequence,
                        block: *block,
                        location: location.clone(),
                    },
                );
                self.reject_pending_eviction_proposals_for_target(
                    block,
                    location,
                    Some(*proposal_id),
                    envelope.arena_generation,
                    envelope.sequence,
                );
                self.counters.evictions_committed =
                    self.counters.evictions_committed.saturating_add(1);
            }
            RuntimeEvent::EvictionCommitted { block, location } => {
                if !self.directory.evict_unpinned_replica(block, location) {
                    return Err(EventReplayError::EvictionRejected);
                }
                self.reject_pending_eviction_proposals_for_target(
                    block,
                    location,
                    None,
                    envelope.arena_generation,
                    envelope.sequence,
                );
                self.counters.evictions_committed =
                    self.counters.evictions_committed.saturating_add(1);
            }
            RuntimeEvent::SessionClosed { session_id } => {
                if !self.sessions.remove(session_id) {
                    return Err(EventReplayError::UnknownSession);
                }
            }
            RuntimeEvent::RuntimeStopped => {
                if !self.sessions.is_empty()
                    || !self.transfers.is_empty()
                    || !self.pins.is_empty()
                    || !self.pending_eviction_proposals.is_empty()
                {
                    return Err(EventReplayError::RuntimeBusy);
                }
                self.directory = ResidencyDirectory::default();
                self.pending_eviction_proposals.clear();
                self.eviction_responses.clear();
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

    /// Validates an APP eviction proposal and returns a correlated admission response.
    ///
    /// Admission is read-only: it neither releases pins nor removes a replica. The caller
    /// must later submit an authoritative EvictionCommitted event through the correlated
    /// commit method.
    #[must_use]
    pub fn evaluate_eviction_proposal(
        &self,
        proposal: &CorrelatedEvictionProposal,
    ) -> CorrelatedEvictionResponse {
        let proposal_id = proposal.proposal_id;
        if proposal_id == 0
            || self.generation != Some(proposal.observed_generation)
            || self.last_sequence != proposal.observed_sequence
        {
            return CorrelatedEvictionResponse::RejectedStale {
                proposal_id,
                current_generation: self.generation,
                current_sequence: self.generation.map(|_| self.last_sequence),
            };
        }
        if location_generation(&proposal.location) != proposal.observed_generation
            || !self.contains_replica(&proposal.block, &proposal.location)
        {
            return CorrelatedEvictionResponse::RejectedStale {
                proposal_id,
                current_generation: self.generation,
                current_sequence: self.generation.map(|_| self.last_sequence),
            };
        }
        if self
            .pins
            .contains_key(&(proposal.block, proposal.location.clone()))
        {
            return CorrelatedEvictionResponse::RejectedPinned {
                proposal_id,
                generation: proposal.observed_generation,
                sequence: self.last_sequence,
            };
        }
        CorrelatedEvictionResponse::Accepted {
            proposal_id,
            generation: proposal.observed_generation,
            sequence: self.last_sequence,
        }
    }

    /// Applies an authoritative physical-eviction event and returns its correlated response.
    ///
    /// Only an EvictionCommitted event for the exact target, same generation, and a sequence
    /// later than the APP observation can produce Committed. Directory mutation still flows
    /// through the normal event processor.
    ///
    /// # Errors
    ///
    /// Returns an event replay error if the supplied event is invalid, stale, pinned,
    /// or does not commit the exact proposed target.
    pub fn apply_correlated_eviction_commit(
        &mut self,
        proposal: &CorrelatedEvictionProposal,
        envelope: &EventEnvelope,
    ) -> Result<CorrelatedEvictionResponse, EventReplayError> {
        if proposal.proposal_id == 0
            || envelope.arena_generation != proposal.observed_generation
            || envelope.sequence <= proposal.observed_sequence
            || !matches!(
                &envelope.event,
                RuntimeEvent::EvictionCommitted { block, location }
                    if *block == proposal.block && *location == proposal.location
            )
        {
            return Err(EventReplayError::EvictionRejected);
        }
        self.apply(envelope)?;
        Ok(CorrelatedEvictionResponse::Committed {
            proposal_id: proposal.proposal_id,
            generation: envelope.arena_generation,
            sequence: envelope.sequence,
            block: proposal.block,
            location: proposal.location.clone(),
        })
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

    /// Returns the sequence of the latest successfully applied event.
    ///
    /// The value is reset to zero when the runtime stops.
    #[must_use]
    pub const fn last_sequence(&self) -> u64 {
        self.last_sequence
    }

    /// Returns the latest correlated response for a proposal identifier, if known.
    #[must_use]
    pub fn eviction_response(&self, proposal_id: u64) -> Option<&CorrelatedEvictionResponse> {
        self.eviction_responses.get(&proposal_id)
    }

    /// Returns whether a logical block currently has a registered physical replica.
    #[must_use]
    pub fn contains_replica(&self, block: &LogicalBlockId, location: &ReplicaLocation) -> bool {
        self.directory
            .get(block)
            .is_some_and(|entry| entry.replicas().any(|replica| replica == location))
    }

    /// Returns a deterministic snapshot of all currently registered replicas for a block.
    ///
    /// The returned locations are exact generation-scoped identities. An empty vector means
    /// that no verified physical replica is currently registered.
    #[must_use]
    pub fn replicas_for(&self, block: &LogicalBlockId) -> Vec<ReplicaLocation> {
        self.directory
            .get(block)
            .map(|entry| entry.replicas().cloned().collect())
            .unwrap_or_default()
    }

    fn reject_pending_eviction_proposals_for_target(
        &mut self,
        block: &LogicalBlockId,
        location: &ReplicaLocation,
        except_proposal_id: Option<u64>,
        generation: u64,
        sequence: u64,
    ) {
        let invalidated = self
            .pending_eviction_proposals
            .iter()
            .filter(|(proposal_id, proposal)| {
                Some(**proposal_id) != except_proposal_id
                    && proposal.block == *block
                    && proposal.location == *location
            })
            .map(|(proposal_id, _)| *proposal_id)
            .collect::<Vec<_>>();
        for proposal_id in invalidated {
            self.pending_eviction_proposals.remove(&proposal_id);
            self.eviction_responses.insert(
                proposal_id,
                CorrelatedEvictionResponse::RejectedStale {
                    proposal_id,
                    current_generation: Some(generation),
                    current_sequence: Some(sequence),
                },
            );
        }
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
        | RuntimeEvent::EvictionCommitted { location, .. }
        | RuntimeEvent::EvictionProposalRequested { location, .. }
        | RuntimeEvent::EvictionCommitConfirmed { location, .. } => Some(location),
        RuntimeEvent::TransferStarted { source, .. } => Some(source),
        _ => None,
    }
}

fn location_generation(location: &ReplicaLocation) -> u64 {
    match location {
        ReplicaLocation::InstanceHbm { generation, .. }
        | ReplicaLocation::Host { generation, .. } => *generation,
        ReplicaLocation::TensorFoldVulkan {
            arena_generation, ..
        } => *arena_generation,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Digest, NamespaceDigest, Parallelism};

    fn manifest() -> crate::CompatibilityManifest {
        crate::CompatibilityManifest {
            engine: "test-engine".into(),
            runtime_abi: "event-v2".into(),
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
    fn replica_snapshot_returns_all_confirmed_locations_in_deterministic_order() {
        let mut processor = RuntimeEventProcessor::default();
        started(&mut processor);
        let id = block();
        let host_location = host(9);
        let hbm_location = hbm(9);

        processor
            .apply(&event(
                2,
                RuntimeEvent::ReplicaPublished {
                    block: id,
                    location: host_location.clone(),
                },
            ))
            .unwrap();
        processor
            .apply(&event(
                3,
                RuntimeEvent::ReplicaPublished {
                    block: id,
                    location: hbm_location.clone(),
                },
            ))
            .unwrap();

        assert_eq!(
            processor.replicas_for(&id),
            vec![hbm_location, host_location]
        );
        assert!(
            processor
                .replicas_for(&LogicalBlockId {
                    namespace: NamespaceDigest(Digest([9; 32])),
                    prefix_digest: Digest([8; 32]),
                })
                .is_empty()
        );
    }

    #[test]
    fn correlated_eviction_admission_and_commit_preserve_proposal_identity() {
        let mut processor = RuntimeEventProcessor::new();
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
        let proposal = CorrelatedEvictionProposal {
            proposal_id: 7001,
            observed_generation: 9,
            observed_sequence: 2,
            block: id,
            location: location.clone(),
        };
        assert_eq!(
            processor.evaluate_eviction_proposal(&proposal),
            CorrelatedEvictionResponse::Accepted {
                proposal_id: 7001,
                generation: 9,
                sequence: 2,
            }
        );
        assert!(processor.contains_replica(&id, &location));
        let committed = processor
            .apply_correlated_eviction_commit(
                &proposal,
                &event(
                    3,
                    RuntimeEvent::EvictionCommitted {
                        block: id,
                        location: location.clone(),
                    },
                ),
            )
            .unwrap();
        assert_eq!(
            committed,
            CorrelatedEvictionResponse::Committed {
                proposal_id: 7001,
                generation: 9,
                sequence: 3,
                block: id,
                location: location.clone(),
            }
        );
        assert!(!processor.contains_replica(&id, &location));
    }

    #[test]
    fn correlated_eviction_rejects_pinned_stale_and_mismatched_commits() {
        let mut processor = RuntimeEventProcessor::new();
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
        let pinned = CorrelatedEvictionProposal {
            proposal_id: 7002,
            observed_generation: 9,
            observed_sequence: 3,
            block: id,
            location: location.clone(),
        };
        assert_eq!(
            processor.evaluate_eviction_proposal(&pinned),
            CorrelatedEvictionResponse::RejectedPinned {
                proposal_id: 7002,
                generation: 9,
                sequence: 3,
            }
        );
        let stale = CorrelatedEvictionProposal {
            observed_sequence: 2,
            ..pinned.clone()
        };
        assert!(matches!(
            processor.evaluate_eviction_proposal(&stale),
            CorrelatedEvictionResponse::RejectedStale {
                proposal_id: 7002,
                ..
            }
        ));
        assert_eq!(
            processor.apply_correlated_eviction_commit(
                &pinned,
                &event(
                    4,
                    RuntimeEvent::EvictionCommitted {
                        block: id,
                        location,
                    },
                ),
            ),
            Err(EventReplayError::EvictionRejected)
        );
        assert_eq!(processor.last_sequence(), 3);
    }
    #[test]
    fn correlated_proposal_event_returns_response_and_commit_preserves_exact_target() {
        let mut processor = RuntimeEventProcessor::new();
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
                RuntimeEvent::EvictionProposalRequested {
                    proposal_id: 501,
                    observed_sequence: 2,
                    block: id,
                    location: location.clone(),
                },
            ))
            .unwrap();
        assert_eq!(
            processor.eviction_response(501),
            Some(&CorrelatedEvictionResponse::Accepted {
                proposal_id: 501,
                generation: 9,
                sequence: 3,
            })
        );
        assert!(processor.contains_replica(&id, &location));
        assert_eq!(
            processor.apply(&event(
                4,
                RuntimeEvent::EvictionCommitConfirmed {
                    proposal_id: 501,
                    observed_sequence: 2,
                    block: id,
                    location: ReplicaLocation::Host {
                        object: 10,
                        generation: 9,
                    },
                },
            )),
            Err(EventReplayError::EvictionRejected)
        );
        assert_eq!(processor.last_sequence(), 3);

        processor
            .apply(&event(
                4,
                RuntimeEvent::PinAcquired {
                    block: id,
                    location: location.clone(),
                },
            ))
            .unwrap();
        assert_eq!(
            processor.apply(&event(
                5,
                RuntimeEvent::EvictionCommitConfirmed {
                    proposal_id: 501,
                    observed_sequence: 2,
                    block: id,
                    location: location.clone(),
                },
            )),
            Err(EventReplayError::PinnedReplica)
        );
        assert_eq!(processor.last_sequence(), 4);
        assert_eq!(
            processor.eviction_response(501),
            Some(&CorrelatedEvictionResponse::RejectedPinned {
                proposal_id: 501,
                generation: 9,
                sequence: 4,
            })
        );
        processor
            .apply(&event(
                5,
                RuntimeEvent::PinReleased {
                    block: id,
                    location: location.clone(),
                },
            ))
            .unwrap();
        processor
            .apply(&event(
                6,
                RuntimeEvent::EvictionCommitConfirmed {
                    proposal_id: 501,
                    observed_sequence: 2,
                    block: id,
                    location: location.clone(),
                },
            ))
            .unwrap();
        assert_eq!(
            processor.eviction_response(501),
            Some(&CorrelatedEvictionResponse::Committed {
                proposal_id: 501,
                generation: 9,
                sequence: 6,
                block: id,
                location: location.clone(),
            })
        );
        assert!(!processor.contains_replica(&id, &location));
        assert_eq!(processor.metrics().evictions_committed, 1);
    }

    #[test]
    fn correlated_proposals_report_pinned_stale_duplicate_and_reject_unmatched_commit() {
        let mut processor = RuntimeEventProcessor::new();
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
        processor
            .apply(&event(
                4,
                RuntimeEvent::EvictionProposalRequested {
                    proposal_id: 502,
                    observed_sequence: 3,
                    block: id,
                    location: location.clone(),
                },
            ))
            .unwrap();
        assert_eq!(
            processor.eviction_response(502),
            Some(&CorrelatedEvictionResponse::RejectedPinned {
                proposal_id: 502,
                generation: 9,
                sequence: 3,
            })
        );

        processor
            .apply(&event(
                5,
                RuntimeEvent::EvictionProposalRequested {
                    proposal_id: 503,
                    observed_sequence: 2,
                    block: id,
                    location: location.clone(),
                },
            ))
            .unwrap();
        assert_eq!(
            processor.eviction_response(503),
            Some(&CorrelatedEvictionResponse::RejectedStale {
                proposal_id: 503,
                current_generation: Some(9),
                current_sequence: Some(4),
            })
        );
        assert_eq!(
            processor.apply(&event(
                6,
                RuntimeEvent::EvictionProposalRequested {
                    proposal_id: 502,
                    observed_sequence: 5,
                    block: id,
                    location: location.clone(),
                },
            )),
            Err(EventReplayError::DuplicateProposal)
        );
        assert_eq!(processor.last_sequence(), 5);
        assert!(processor.contains_replica(&id, &location));
        assert_eq!(
            processor.apply(&event(
                6,
                RuntimeEvent::EvictionCommitConfirmed {
                    proposal_id: 999,
                    observed_sequence: 3,
                    block: id,
                    location,
                },
            )),
            Err(EventReplayError::EvictionRejected)
        );
        assert_eq!(processor.last_sequence(), 5);
    }
    #[test]
    fn correlated_commit_resolves_other_accepted_proposals_for_same_replica() {
        let mut processor = RuntimeEventProcessor::new();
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
        for (sequence, proposal_id, observed_sequence) in [(3, 601, 2), (4, 602, 3)] {
            processor
                .apply(&event(
                    sequence,
                    RuntimeEvent::EvictionProposalRequested {
                        proposal_id,
                        observed_sequence,
                        block: id,
                        location: location.clone(),
                    },
                ))
                .unwrap();
            assert!(matches!(
                processor.eviction_response(proposal_id),
                Some(CorrelatedEvictionResponse::Accepted { .. })
            ));
        }
        processor
            .apply(&event(
                5,
                RuntimeEvent::EvictionCommitConfirmed {
                    proposal_id: 601,
                    observed_sequence: 2,
                    block: id,
                    location: location.clone(),
                },
            ))
            .unwrap();
        assert!(matches!(
            processor.eviction_response(602),
            Some(CorrelatedEvictionResponse::RejectedStale {
                current_sequence: Some(5),
                ..
            })
        ));
        assert!(!processor.contains_replica(&id, &location));
        processor
            .apply(&event(6, RuntimeEvent::RuntimeStopped))
            .unwrap();
    }
}
