//! Versioned, engine-neutral runtime lifecycle events.
//!
//! This is a typed in-process contract only. It provides no transport, persistence,
//! scheduling, or authority over engine-owned allocations.

use crate::{CompatibilityManifest, LogicalBlockId, ReplicaLocation};

/// Current runtime-event protocol version.
pub const EVENT_PROTOCOL_VERSION: u16 = 2;

/// One ordered event emitted by an engine adapter.
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventEnvelope {
    /// Version of the event contract.
    pub protocol_version: u16,
    /// Strictly increasing sequence number within one runtime generation.
    pub sequence: u64,
    /// Process/arena generation owning the referenced runtime state.
    pub arena_generation: u64,
    /// Typed lifecycle event.
    pub event: RuntimeEvent,
}

impl EventEnvelope {
    /// Creates an envelope using the current event protocol version.
    #[must_use]
    pub fn new(sequence: u64, arena_generation: u64, event: RuntimeEvent) -> Self {
        Self {
            protocol_version: EVENT_PROTOCOL_VERSION,
            sequence,
            arena_generation,
            event,
        }
    }
}

/// Engine-neutral lifecycle facts reported by an adapter.
#[expect(
    clippy::large_enum_variant,
    reason = "Keep Box out of the public event API; the owned manifest is emitted only once per runtime."
)]
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RuntimeEvent {
    /// Runtime is ready and declares its exact compatibility manifest.
    RuntimeStarted {
        /// Exact compatibility manifest declared by the runtime.
        manifest: CompatibilityManifest,
    },
    /// A request session becomes visible to the policy layer.
    SessionOpened {
        /// Stable non-empty identifier of the newly visible request session.
        session_id: String,
    },
    /// A prompt and its canonical exact-prefix identities were observed.
    PromptObserved {
        /// Stable session identifier.
        session_id: String,
        /// Engine request sequence, independent of event sequence.
        request_sequence: u64,
        /// Canonical prefix blocks in prompt order.
        blocks: Vec<LogicalBlockId>,
    },
    /// Engine confirms that a physical replica is fully published and valid.
    ReplicaPublished {
        /// Exact logical block made available at the physical location.
        block: LogicalBlockId,
        /// Physical replica fully written, verified, and published by the engine.
        location: ReplicaLocation,
    },
    /// Engine confirms a pin was acquired for one exact replica generation.
    PinAcquired {
        /// Logical block whose replica was pinned.
        block: LogicalBlockId,
        /// Exact physical replica generation protected from reclamation.
        location: ReplicaLocation,
    },
    /// Engine confirms a previously acquired pin was released.
    PinReleased {
        /// Logical block whose replica pin was released.
        block: LogicalBlockId,
        /// Exact physical replica generation whose pin was released.
        location: ReplicaLocation,
    },
    /// A transfer has started; source remains authoritative until commit.
    TransferStarted {
        /// Opaque transfer identifier, unique within this arena generation.
        transfer_id: u64,
        /// Exact logical block identity.
        block: LogicalBlockId,
        /// Source replica held pinned by the engine.
        source: ReplicaLocation,
        /// Reserved destination replica.
        destination: ReplicaLocation,
        /// Generation ticket fencing this transfer.
        generation: u64,
    },
    /// Engine confirms destination verification and publication.
    TransferCommitted {
        /// Identifier assigned when the transfer was started.
        transfer_id: u64,
        /// Generation ticket observed by the engine when committing the transfer.
        observed_generation: u64,
    },
    /// Engine reports a failed or cancelled transfer.
    TransferAborted {
        /// Identifier assigned when the failed or cancelled transfer was started.
        transfer_id: u64,
    },
    /// Policy proposes reclaiming a replica; this is not physical eviction.
    EvictionProposed {
        /// Logical block selected for possible eviction.
        block: LogicalBlockId,
        /// Exact replica considered by policy; no physical release is implied.
        location: ReplicaLocation,
    },
    /// Engine confirms physical reclamation has completed.
    EvictionCommitted {
        /// Logical block whose physical replica was reclaimed.
        block: LogicalBlockId,
        /// Exact physical replica generation confirmed as released by the engine.
        location: ReplicaLocation,
    },
    /// APP submits a correlated request to consider one exact physical replica for eviction.
    ///
    /// The envelope generation identifies the arena generation. observed_sequence is
    /// the CoRE cursor APP used when constructing the proposal.
    EvictionProposalRequested {
        /// Caller-assigned correlation identifier; non-zero and unique per runtime.
        proposal_id: u64,
        /// Last CoRE sequence observed by APP before submitting this request.
        observed_sequence: u64,
        /// Exact logical block identity.
        block: LogicalBlockId,
        /// Exact physical replica selected by APP.
        location: ReplicaLocation,
    },
    /// Engine reports that physical reclamation for an accepted proposal has completed.
    ///
    /// This event must be emitted only after the allocator has physically committed the
    /// exact retirement. The processor verifies it against the accepted proposal ID.
    EvictionCommitConfirmed {
        /// Correlation identifier from the accepted proposal.
        proposal_id: u64,
        /// CoRE sequence APP observed when the proposal was submitted.
        observed_sequence: u64,
        /// Exact logical block identity.
        block: LogicalBlockId,
        /// Exact physical replica that was physically reclaimed.
        location: ReplicaLocation,
    },
    /// A request session has ended.
    SessionClosed {
        /// Stable identifier of the session that ended.
        session_id: String,
    },
    /// Runtime is stopping; all arena-scoped handles become invalid.
    RuntimeStopped,
}

/// Validation failures for an event envelope.
#[must_use]
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EventError {
    /// Adapter emitted an unsupported protocol version.
    UnsupportedVersion,
    /// Event sequence numbers must be non-zero and strictly increasing.
    NonMonotonicSequence,
    /// Arena generation must be non-zero.
    ZeroArenaGeneration,
    /// Event belongs to a different process/arena generation.
    StaleArenaGeneration,
    /// A required identifier is empty or zero.
    InvalidIdentifier,
    /// Transfer generation must be non-zero.
    ZeroTransferGeneration,
}

impl std::fmt::Display for EventError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let message = match self {
            Self::UnsupportedVersion => "unsupported runtime event protocol version",
            Self::NonMonotonicSequence => "runtime event sequence is not strictly increasing",
            Self::ZeroArenaGeneration => "arena generation must be non-zero",
            Self::StaleArenaGeneration => "runtime event belongs to a stale arena generation",
            Self::InvalidIdentifier => "runtime event contains an empty or zero identifier",
            Self::ZeroTransferGeneration => "transfer generation must be non-zero",
        };
        formatter.write_str(message)
    }
}

impl std::error::Error for EventError {}

impl EventEnvelope {
    /// Validates protocol version, ordering, generation and required event identifiers.
    ///
    /// expected_generation is None only while accepting the initial RuntimeStarted event.
    /// After startup, callers must pass the active arena generation.
    ///
    /// # Errors
    ///
    /// Returns EventError when the envelope is unsupported, out of order, stale,
    /// or contains an invalid required identifier.
    pub fn validate(
        &self,
        expected_generation: Option<u64>,
        previous_sequence: u64,
    ) -> Result<(), EventError> {
        if self.protocol_version != EVENT_PROTOCOL_VERSION {
            return Err(EventError::UnsupportedVersion);
        }
        if self.sequence == 0 || self.sequence <= previous_sequence {
            return Err(EventError::NonMonotonicSequence);
        }
        if self.arena_generation == 0 {
            return Err(EventError::ZeroArenaGeneration);
        }
        match expected_generation {
            Some(expected) if self.arena_generation != expected => {
                return Err(EventError::StaleArenaGeneration);
            }
            None if !matches!(&self.event, RuntimeEvent::RuntimeStarted { .. }) => {
                return Err(EventError::StaleArenaGeneration);
            }
            _ => {}
        }
        match &self.event {
            RuntimeEvent::SessionOpened { session_id }
            | RuntimeEvent::SessionClosed { session_id } => {
                if session_id.is_empty() {
                    return Err(EventError::InvalidIdentifier);
                }
            }
            RuntimeEvent::PromptObserved {
                session_id,
                request_sequence,
                ..
            } => {
                if session_id.is_empty() || *request_sequence == 0 {
                    return Err(EventError::InvalidIdentifier);
                }
            }
            RuntimeEvent::TransferStarted {
                transfer_id,
                generation,
                ..
            } => {
                if *transfer_id == 0 {
                    return Err(EventError::InvalidIdentifier);
                }
                if *generation == 0 {
                    return Err(EventError::ZeroTransferGeneration);
                }
            }
            RuntimeEvent::TransferCommitted {
                transfer_id,
                observed_generation,
            } => {
                if *transfer_id == 0 {
                    return Err(EventError::InvalidIdentifier);
                }
                if *observed_generation == 0 {
                    return Err(EventError::ZeroTransferGeneration);
                }
            }
            RuntimeEvent::TransferAborted { transfer_id } if *transfer_id == 0 => {
                return Err(EventError::InvalidIdentifier);
            }
            RuntimeEvent::EvictionProposalRequested { proposal_id, .. }
            | RuntimeEvent::EvictionCommitConfirmed { proposal_id, .. }
                if *proposal_id == 0 =>
            {
                return Err(EventError::InvalidIdentifier);
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Digest, NamespaceDigest, Parallelism};

    fn manifest() -> CompatibilityManifest {
        CompatibilityManifest {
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

    fn envelope(sequence: u64, generation: u64, event: RuntimeEvent) -> EventEnvelope {
        EventEnvelope::new(sequence, generation, event)
    }

    #[test]
    fn startup_is_the_only_event_accepted_without_an_existing_generation() {
        let started = envelope(
            1,
            9,
            RuntimeEvent::RuntimeStarted {
                manifest: manifest(),
            },
        );
        assert_eq!(started.validate(None, 0), Ok(()));
        let prompt = envelope(
            2,
            9,
            RuntimeEvent::PromptObserved {
                session_id: "s1".into(),
                request_sequence: 1,
                blocks: Vec::new(),
            },
        );
        assert_eq!(
            prompt.validate(None, 1),
            Err(EventError::StaleArenaGeneration)
        );
    }

    #[test]
    fn sequence_must_increase_strictly() {
        let event = envelope(4, 9, RuntimeEvent::RuntimeStopped);
        assert_eq!(
            event.validate(Some(9), 4),
            Err(EventError::NonMonotonicSequence)
        );
        assert_eq!(event.validate(Some(9), 3), Ok(()));
    }

    #[test]
    fn stale_arena_generation_is_rejected() {
        let event = envelope(2, 8, RuntimeEvent::RuntimeStopped);
        assert_eq!(
            event.validate(Some(9), 1),
            Err(EventError::StaleArenaGeneration)
        );
    }

    #[test]
    fn unsupported_protocol_and_zero_generation_are_rejected() {
        let mut event = envelope(1, 9, RuntimeEvent::RuntimeStopped);
        event.protocol_version += 1;
        assert_eq!(
            event.validate(Some(9), 0),
            Err(EventError::UnsupportedVersion)
        );
        event.protocol_version = EVENT_PROTOCOL_VERSION;
        event.arena_generation = 0;
        assert_eq!(
            event.validate(Some(9), 0),
            Err(EventError::ZeroArenaGeneration)
        );
    }

    #[test]
    fn transfer_identifiers_and_generations_are_validated() {
        let transfer = envelope(
            1,
            9,
            RuntimeEvent::TransferStarted {
                transfer_id: 0,
                block: crate::LogicalBlockId {
                    namespace: NamespaceDigest(Digest([1; 32])),
                    prefix_digest: Digest([2; 32]),
                },
                source: ReplicaLocation::Host {
                    object: 1,
                    generation: 1,
                },
                destination: ReplicaLocation::InstanceHbm {
                    instance: 0,
                    allocation: 1,
                    generation: 1,
                },
                generation: 1,
            },
        );
        assert_eq!(
            transfer.validate(Some(9), 0),
            Err(EventError::InvalidIdentifier)
        );
        let zero_generation = envelope(
            1,
            9,
            RuntimeEvent::TransferCommitted {
                transfer_id: 1,
                observed_generation: 0,
            },
        );
        assert_eq!(
            zero_generation.validate(Some(9), 0),
            Err(EventError::ZeroTransferGeneration)
        );
    }

    #[test]
    fn session_and_request_identifiers_must_be_non_empty() {
        let event = envelope(
            1,
            9,
            RuntimeEvent::PromptObserved {
                session_id: String::new(),
                request_sequence: 1,
                blocks: Vec::new(),
            },
        );
        assert_eq!(
            event.validate(Some(9), 0),
            Err(EventError::InvalidIdentifier)
        );
    }
    #[test]
    fn correlated_eviction_events_require_nonzero_proposal_ids() {
        let block = crate::LogicalBlockId {
            namespace: NamespaceDigest(Digest([1; 32])),
            prefix_digest: Digest([2; 32]),
        };
        let location = ReplicaLocation::Host {
            object: 1,
            generation: 9,
        };
        let requested = envelope(
            2,
            9,
            RuntimeEvent::EvictionProposalRequested {
                proposal_id: 0,
                observed_sequence: 1,
                block,
                location: location.clone(),
            },
        );
        assert_eq!(
            requested.validate(Some(9), 1),
            Err(EventError::InvalidIdentifier)
        );
        let committed = envelope(
            2,
            9,
            RuntimeEvent::EvictionCommitConfirmed {
                proposal_id: 0,
                observed_sequence: 1,
                block,
                location,
            },
        );
        assert_eq!(
            committed.validate(Some(9), 1),
            Err(EventError::InvalidIdentifier)
        );
    }
}
