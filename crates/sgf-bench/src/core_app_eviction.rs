//! APP eviction proposals addressed to one exact CoRE physical replica.
//!
//! Validation is read-only and generation/sequence fenced. Acceptance is not a physical
//! eviction: CoRE must still revalidate pins and allocator constraints and commit the event.
use sgf_cache::{
    CorrelatedEvictionResponse, EventEnvelope, LogicalBlockId, ReplicaLocation, RuntimeEvent,
};

use crate::CoreReplicaResidencyState;
use crate::core_app_replica_lifecycle::{CoreReplicaLifecycleKind, CoreReplicaLifecycleOperation};

/// A policy proposal to reclaim one exact physical replica observed in CoRE residency.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CoreReplicaEvictionProposal {
    /// Caller-assigned identifier used to correlate the response with this proposal.
    pub proposal_id: u64,
    /// Arena generation in which the target replica was observed.
    pub observed_generation: u64,
    /// Shared CoRE sequence at which the residency observation was made.
    pub observed_sequence: u64,
    /// Exact logical identity of the block selected by APP policy.
    pub block: LogicalBlockId,
    /// Exact physical replica selected for possible reclamation.
    pub location: ReplicaLocation,
}

impl CoreReplicaEvictionProposal {
    /// Encodes this APP proposal as an ordered CoRE request event.
    ///
    /// The caller supplies the next event sequence from the authoritative CoRE stream.
    /// The processor validates it against observed_sequence and returns a response that
    /// can be retrieved by proposal_id.
    #[must_use]
    pub fn request_envelope(&self, sequence: u64) -> EventEnvelope {
        EventEnvelope::new(
            sequence,
            self.observed_generation,
            RuntimeEvent::EvictionProposalRequested {
                proposal_id: self.proposal_id,
                observed_sequence: self.observed_sequence,
                block: self.block,
                location: self.location.clone(),
            },
        )
    }

    /// Encodes the allocator's completed physical retirement as a correlated CoRE event.
    ///
    /// Engine adapters must call this only after the exact physical operation has committed.
    /// The processor independently checks the accepted proposal and current pin state.
    #[must_use]
    pub fn commit_confirmed_envelope(&self, sequence: u64) -> EventEnvelope {
        EventEnvelope::new(
            sequence,
            self.observed_generation,
            RuntimeEvent::EvictionCommitConfirmed {
                proposal_id: self.proposal_id,
                observed_sequence: self.observed_sequence,
                block: self.block,
                location: self.location.clone(),
            },
        )
    }
}

/// CoRE's response to an APP eviction proposal.
///
/// Accepted means the request passed CoRE's admission checks; it is not a physical
/// eviction. Committed is reserved for an already-committed authoritative CoRE retire
/// operation. Rejections never mutate APP residency.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CoreReplicaEvictionResponse {
    /// CoRE accepted the request for physical processing at this stream position.
    Accepted {
        /// Identifier copied from the originating proposal.
        proposal_id: u64,
        /// Arena generation in which the request was accepted.
        generation: u64,
        /// CoRE sequence at which acceptance was recorded.
        sequence: u64,
    },
    /// CoRE rejected the exact replica because it was pinned at validation time.
    RejectedPinned {
        /// Identifier copied from the originating proposal.
        proposal_id: u64,
        /// Active arena generation.
        generation: u64,
        /// Latest committed CoRE sequence when the pin rejection was determined.
        sequence: u64,
    },
    /// CoRE rejected the proposal because its observed generation or sequence was stale.
    RejectedStale {
        /// Identifier copied from the originating proposal.
        proposal_id: u64,
        /// Current arena generation, if a runtime is active.
        current_generation: Option<u64>,
        /// Current authoritative CoRE sequence, if a runtime is active.
        current_sequence: Option<u64>,
    },
    /// The exact physical replica was retired by an authoritative CoRE lifecycle event.
    ///
    /// This response must be created only from the committed retire operation, never from
    /// proposal acceptance or a policy decision.
    Committed {
        /// Identifier of the proposal whose exact target was retired.
        proposal_id: u64,
        /// Authoritative committed lifecycle operation.
        operation: CoreReplicaLifecycleOperation,
    },
}

/// Why an authoritative retire operation cannot confirm an APP eviction proposal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CoreReplicaEvictionResponseError {
    /// The lifecycle operation publishes a replica instead of retiring it.
    NotRetirement,
    /// The committed operation targets a different logical block or physical replica.
    TargetMismatch,
    /// The committed operation belongs to a different arena generation.
    GenerationMismatch { proposal: u64, operation: u64 },
    /// The physical location embeds a generation different from the operation.
    LocationGenerationMismatch { operation: u64, location: u64 },
    /// The committed operation does not advance beyond the proposal's observation.
    NonAdvancingSequence { observed: u64, committed: u64 },
}

impl std::fmt::Display for CoreReplicaEvictionResponseError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotRetirement => {
                formatter.write_str("confirmation requires a committed retire operation")
            }
            Self::TargetMismatch => {
                formatter.write_str("committed operation does not match the proposal target")
            }
            Self::GenerationMismatch {
                proposal,
                operation,
            } => write!(
                formatter,
                "committed operation generation {operation} does not match proposal generation {proposal}"
            ),
            Self::LocationGenerationMismatch {
                operation,
                location,
            } => write!(
                formatter,
                "committed operation generation {operation} does not match location generation {location}"
            ),
            Self::NonAdvancingSequence {
                observed,
                committed,
            } => write!(
                formatter,
                "committed sequence {committed} does not advance proposal observation {observed}"
            ),
        }
    }
}

impl std::error::Error for CoreReplicaEvictionResponseError {}

impl CoreReplicaEvictionResponse {
    /// Converts the processor's correlated event response into APP's lifecycle contract.
    ///
    /// A committed processor response is expanded into an exact Retire operation. The APP
    /// projection still changes only when that operation is ingested separately.
    #[must_use]
    pub fn from_processor_response(response: CorrelatedEvictionResponse) -> Self {
        match response {
            CorrelatedEvictionResponse::Accepted {
                proposal_id,
                generation,
                sequence,
            } => Self::Accepted {
                proposal_id,
                generation,
                sequence,
            },
            CorrelatedEvictionResponse::RejectedPinned {
                proposal_id,
                generation,
                sequence,
            } => Self::RejectedPinned {
                proposal_id,
                generation,
                sequence,
            },
            CorrelatedEvictionResponse::RejectedStale {
                proposal_id,
                current_generation,
                current_sequence,
            } => Self::RejectedStale {
                proposal_id,
                current_generation,
                current_sequence,
            },
            CorrelatedEvictionResponse::Committed {
                proposal_id,
                generation,
                sequence,
                block,
                location,
            } => Self::Committed {
                proposal_id,
                operation: CoreReplicaLifecycleOperation {
                    arena_generation: generation,
                    sequence,
                    block,
                    location,
                    kind: CoreReplicaLifecycleKind::Retire,
                },
            },
        }
    }

    /// Builds a committed response from an already-committed CoRE retirement operation.
    ///
    /// The operation must retire the exact proposed (logical block, physical replica) pair
    /// in the same generation at a strictly later CoRE sequence. This constructor does not
    /// apply the operation to APP residency; consumers must separately ingest that
    /// authoritative lifecycle event through CoreReplicaResidencyState.
    ///
    /// # Errors
    ///
    /// Returns an error if the operation is not a retirement of the exact proposal target,
    /// belongs to another generation, or does not advance the observed sequence.
    pub fn from_committed_operation(
        proposal: &CoreReplicaEvictionProposal,
        operation: CoreReplicaLifecycleOperation,
    ) -> Result<Self, CoreReplicaEvictionResponseError> {
        if operation.kind != CoreReplicaLifecycleKind::Retire {
            return Err(CoreReplicaEvictionResponseError::NotRetirement);
        }
        if operation.arena_generation != proposal.observed_generation {
            return Err(CoreReplicaEvictionResponseError::GenerationMismatch {
                proposal: proposal.observed_generation,
                operation: operation.arena_generation,
            });
        }
        let embedded_generation = location_generation(&operation.location);
        if embedded_generation != operation.arena_generation {
            return Err(
                CoreReplicaEvictionResponseError::LocationGenerationMismatch {
                    operation: operation.arena_generation,
                    location: embedded_generation,
                },
            );
        }
        if operation.block != proposal.block || operation.location != proposal.location {
            return Err(CoreReplicaEvictionResponseError::TargetMismatch);
        }
        if operation.sequence <= proposal.observed_sequence {
            return Err(CoreReplicaEvictionResponseError::NonAdvancingSequence {
                observed: proposal.observed_sequence,
                committed: operation.sequence,
            });
        }
        Ok(Self::Committed {
            proposal_id: proposal.proposal_id,
            operation,
        })
    }
}

/// Why an APP eviction proposal cannot be validated against current residency.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CoreReplicaEvictionError {
    /// No authoritative residency observation has been accepted yet.
    NoActiveResidency,
    /// Proposal belongs to an older or different arena generation.
    StaleGeneration { current: u64, observed: u64 },
    /// Residency changed after the proposal was produced.
    StaleSequence { current: u64, observed: u64 },
    /// The physical location embeds a generation different from the proposal.
    GenerationMismatch { proposal: u64, location: u64 },
    /// The logical block has no currently projected physical replicas.
    UnknownLogicalBlock,
    /// The exact physical replica is not currently projected for this logical block.
    ReplicaNotResident,
}

impl std::fmt::Display for CoreReplicaEvictionError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoActiveResidency => formatter.write_str("no active CoRE residency observation"),
            Self::StaleGeneration { current, observed } => write!(
                formatter,
                "eviction proposal generation {observed} does not match active generation {current}"
            ),
            Self::StaleSequence { current, observed } => write!(
                formatter,
                "eviction proposal sequence {observed} does not match current sequence {current}"
            ),
            Self::GenerationMismatch { proposal, location } => write!(
                formatter,
                "proposal generation {proposal} does not match replica location generation {location}"
            ),
            Self::UnknownLogicalBlock => {
                formatter.write_str("eviction proposal targets an unknown logical block")
            }
            Self::ReplicaNotResident => {
                formatter.write_str("eviction proposal targets a replica that is not resident")
            }
        }
    }
}

impl std::error::Error for CoreReplicaEvictionError {}

fn location_generation(location: &ReplicaLocation) -> u64 {
    match location {
        ReplicaLocation::InstanceHbm { generation, .. }
        | ReplicaLocation::Host { generation, .. } => *generation,
        ReplicaLocation::TensorFoldVulkan {
            arena_generation, ..
        } => *arena_generation,
    }
}

impl CoreReplicaResidencyState {
    /// Validates an APP eviction proposal against the exact current residency observation.
    ///
    /// The proposal must name the active generation, the exact latest shared CoRE sequence,
    /// and a currently projected (LogicalBlockId, ReplicaLocation) pair. This method is
    /// read-only: success does not retire the replica or reserve it for eviction. CoRE must
    /// revalidate physical constraints (including pins) and commit the actual operation.
    ///
    /// # Errors
    ///
    /// Returns an error if no observation exists, the generation/sequence is stale, or the
    /// exact logical/physical replica pair is not currently resident.
    pub fn validate_eviction_proposal(
        &self,
        proposal: &CoreReplicaEvictionProposal,
    ) -> Result<(), CoreReplicaEvictionError> {
        let current_generation = self
            .generation()
            .ok_or(CoreReplicaEvictionError::NoActiveResidency)?;
        if proposal.observed_generation != current_generation {
            return Err(CoreReplicaEvictionError::StaleGeneration {
                current: current_generation,
                observed: proposal.observed_generation,
            });
        }
        let current_sequence = self
            .last_sequence()
            .ok_or(CoreReplicaEvictionError::NoActiveResidency)?;
        if proposal.observed_sequence != current_sequence {
            return Err(CoreReplicaEvictionError::StaleSequence {
                current: current_sequence,
                observed: proposal.observed_sequence,
            });
        }
        let embedded_generation = location_generation(&proposal.location);
        if embedded_generation != proposal.observed_generation {
            return Err(CoreReplicaEvictionError::GenerationMismatch {
                proposal: proposal.observed_generation,
                location: embedded_generation,
            });
        }
        let replicas = self
            .replicas_for(&proposal.block)
            .ok_or(CoreReplicaEvictionError::UnknownLogicalBlock)?;
        if !replicas.contains(&proposal.location) {
            return Err(CoreReplicaEvictionError::ReplicaNotResident);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CoreReplicaResidencyState;
    use crate::core_app_replica_lifecycle::{
        CoreReplicaLifecycleKind, CoreReplicaLifecycleOperation,
    };
    use sgf_cache::{Digest, NamespaceDigest};

    fn block(value: u8) -> LogicalBlockId {
        LogicalBlockId {
            namespace: NamespaceDigest(Digest([1; 32])),
            prefix_digest: Digest([value; 32]),
        }
    }

    fn location(allocation: u64, generation: u64) -> ReplicaLocation {
        ReplicaLocation::InstanceHbm {
            instance: 0,
            allocation,
            generation,
        }
    }

    fn publish(
        state: &mut CoreReplicaResidencyState,
        sequence: u64,
        block: LogicalBlockId,
        location: ReplicaLocation,
    ) {
        state
            .apply_event(&CoreReplicaLifecycleOperation {
                arena_generation: 7,
                sequence,
                block,
                location,
                kind: CoreReplicaLifecycleKind::Publish,
            })
            .unwrap();
    }

    fn proposal(
        sequence: u64,
        block: LogicalBlockId,
        location: ReplicaLocation,
    ) -> CoreReplicaEvictionProposal {
        CoreReplicaEvictionProposal {
            proposal_id: 41,
            observed_generation: 7,
            observed_sequence: sequence,
            block,
            location,
        }
    }

    #[test]
    fn validates_exact_replica_without_mutating_sibling_replicas_or_cursor() {
        let key = block(1);
        let first = location(10, 7);
        let sibling = location(11, 7);
        let mut state = CoreReplicaResidencyState::new();
        publish(&mut state, 1, key, first.clone());
        publish(&mut state, 2, key, sibling.clone());
        let before = state.replicas_for(&key).cloned();

        assert_eq!(
            state.validate_eviction_proposal(&proposal(2, key, first.clone())),
            Ok(())
        );
        assert_eq!(state.replicas_for(&key).cloned(), before);
        assert_eq!(state.last_sequence(), Some(2));
        assert_eq!(state.physical_replicas(), 2);
    }

    #[test]
    fn rejects_stale_sequence_and_generation() {
        let key = block(2);
        let copy = location(20, 7);
        let mut state = CoreReplicaResidencyState::new();
        publish(&mut state, 3, key, copy.clone());

        assert_eq!(
            state.validate_eviction_proposal(&proposal(2, key, copy.clone())),
            Err(CoreReplicaEvictionError::StaleSequence {
                current: 3,
                observed: 2,
            })
        );
        let mut stale_generation = proposal(3, key, copy.clone());
        stale_generation.observed_generation = 6;
        assert_eq!(
            state.validate_eviction_proposal(&stale_generation),
            Err(CoreReplicaEvictionError::StaleGeneration {
                current: 7,
                observed: 6,
            })
        );
        assert_eq!(
            state.replicas_for(&key),
            Some(&std::collections::BTreeSet::from([copy]))
        );
        assert_eq!(state.last_sequence(), Some(3));
    }

    #[test]
    fn rejects_nonresident_physical_sibling_and_unknown_block() {
        let key = block(3);
        let other = block(4);
        let resident = location(30, 7);
        let absent = location(31, 7);
        let mut state = CoreReplicaResidencyState::new();
        publish(&mut state, 1, key, resident);

        assert_eq!(
            state.validate_eviction_proposal(&proposal(1, key, absent)),
            Err(CoreReplicaEvictionError::ReplicaNotResident)
        );
        assert_eq!(
            state.validate_eviction_proposal(&proposal(1, other, location(32, 7))),
            Err(CoreReplicaEvictionError::UnknownLogicalBlock)
        );
    }

    #[test]
    fn rejects_location_generation_mismatch_and_empty_state() {
        let key = block(5);
        let mut state = CoreReplicaResidencyState::new();
        assert_eq!(
            state.validate_eviction_proposal(&proposal(1, key, location(50, 7))),
            Err(CoreReplicaEvictionError::NoActiveResidency)
        );
        publish(&mut state, 1, key, location(50, 7));
        assert_eq!(
            state.validate_eviction_proposal(&proposal(1, key, location(50, 6))),
            Err(CoreReplicaEvictionError::GenerationMismatch {
                proposal: 7,
                location: 6,
            })
        );
    }

    #[test]
    fn committed_response_requires_exact_authoritative_retire_and_is_separate_from_projection() {
        let key = block(6);
        let copy = location(60, 7);
        let mut state = CoreReplicaResidencyState::new();
        publish(&mut state, 1, key, copy.clone());
        let mut request = proposal(1, key, copy.clone());
        request.proposal_id = 9001;
        let operation = CoreReplicaLifecycleOperation {
            arena_generation: 7,
            sequence: 2,
            block: key,
            location: copy.clone(),
            kind: CoreReplicaLifecycleKind::Retire,
        };

        let response =
            CoreReplicaEvictionResponse::from_committed_operation(&request, operation.clone())
                .unwrap();
        assert_eq!(
            response,
            CoreReplicaEvictionResponse::Committed {
                proposal_id: 9001,
                operation: operation.clone(),
            }
        );
        // Constructing the response cannot mutate APP's confirmed residency.
        assert!(state.replicas_for(&key).is_some());
        assert_eq!(state.last_sequence(), Some(1));

        state.apply_event(&operation).unwrap();
        assert!(state.replicas_for(&key).is_none());
        assert_eq!(state.last_sequence(), Some(2));
    }

    #[test]
    fn committed_response_rejects_non_retirement_wrong_target_generation_and_sequence() {
        let key = block(7);
        let copy = location(70, 7);
        let mut request = proposal(4, key, copy.clone());
        request.proposal_id = 9002;

        let operation =
            |sequence, block, location, generation, kind| CoreReplicaLifecycleOperation {
                arena_generation: generation,
                sequence,
                block,
                location,
                kind,
            };
        assert_eq!(
            CoreReplicaEvictionResponse::from_committed_operation(
                &request,
                operation(5, key, copy.clone(), 7, CoreReplicaLifecycleKind::Publish),
            ),
            Err(CoreReplicaEvictionResponseError::NotRetirement)
        );
        assert_eq!(
            CoreReplicaEvictionResponse::from_committed_operation(
                &request,
                operation(5, key, location(71, 7), 7, CoreReplicaLifecycleKind::Retire),
            ),
            Err(CoreReplicaEvictionResponseError::TargetMismatch)
        );
        assert_eq!(
            CoreReplicaEvictionResponse::from_committed_operation(
                &request,
                operation(5, key, copy.clone(), 8, CoreReplicaLifecycleKind::Retire),
            ),
            Err(CoreReplicaEvictionResponseError::GenerationMismatch {
                proposal: 7,
                operation: 8,
            })
        );
        assert_eq!(
            CoreReplicaEvictionResponse::from_committed_operation(
                &request,
                operation(4, key, copy, 7, CoreReplicaLifecycleKind::Retire),
            ),
            Err(CoreReplicaEvictionResponseError::NonAdvancingSequence {
                observed: 4,
                committed: 4,
            })
        );
        assert_eq!(
            CoreReplicaEvictionResponse::from_committed_operation(
                &request,
                operation(5, key, location(70, 6), 7, CoreReplicaLifecycleKind::Retire),
            ),
            Err(
                CoreReplicaEvictionResponseError::LocationGenerationMismatch {
                    operation: 7,
                    location: 6,
                }
            )
        );
    }

    #[test]
    fn response_kinds_keep_request_correlation_and_distinguish_admission_from_commit() {
        let accepted = CoreReplicaEvictionResponse::Accepted {
            proposal_id: 17,
            generation: 7,
            sequence: 9,
        };
        let pinned = CoreReplicaEvictionResponse::RejectedPinned {
            proposal_id: 17,
            generation: 7,
            sequence: 8,
        };
        let stale = CoreReplicaEvictionResponse::RejectedStale {
            proposal_id: 17,
            current_generation: Some(8),
            current_sequence: Some(2),
        };

        assert!(matches!(
            accepted,
            CoreReplicaEvictionResponse::Accepted {
                proposal_id: 17,
                ..
            }
        ));
        assert!(matches!(
            pinned,
            CoreReplicaEvictionResponse::RejectedPinned {
                proposal_id: 17,
                ..
            }
        ));
        assert!(matches!(
            stale,
            CoreReplicaEvictionResponse::RejectedStale {
                proposal_id: 17,
                ..
            }
        ));
    }
    #[test]
    fn proposal_envelopes_and_processor_responses_preserve_correlation() {
        let key = block(8);
        let copy = location(80, 7);
        let mut request = proposal(12, key, copy.clone());
        request.proposal_id = 771;

        let requested = request.request_envelope(13);
        assert_eq!(requested.sequence, 13);
        assert_eq!(requested.arena_generation, 7);
        assert_eq!(
            requested.event,
            sgf_cache::RuntimeEvent::EvictionProposalRequested {
                proposal_id: 771,
                observed_sequence: 12,
                block: key,
                location: copy.clone(),
            }
        );
        let committed = request.commit_confirmed_envelope(14);
        assert_eq!(
            committed.event,
            sgf_cache::RuntimeEvent::EvictionCommitConfirmed {
                proposal_id: 771,
                observed_sequence: 12,
                block: key,
                location: copy.clone(),
            }
        );

        let response = CoreReplicaEvictionResponse::from_processor_response(
            sgf_cache::CorrelatedEvictionResponse::Committed {
                proposal_id: 771,
                generation: 7,
                sequence: 14,
                block: key,
                location: copy.clone(),
            },
        );
        assert_eq!(
            response,
            CoreReplicaEvictionResponse::Committed {
                proposal_id: 771,
                operation: CoreReplicaLifecycleOperation {
                    arena_generation: 7,
                    sequence: 14,
                    block: key,
                    location: copy,
                    kind: CoreReplicaLifecycleKind::Retire,
                },
            }
        );
    }
}
