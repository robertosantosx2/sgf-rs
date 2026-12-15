//! APP eviction proposals addressed to one exact CoRE physical replica.
//!
//! Validation is read-only and generation/sequence fenced. Acceptance is not a physical
//! eviction: CoRE must still revalidate pins and allocator constraints and commit the event.
use sgf_cache::{LogicalBlockId, ReplicaLocation};

use crate::CoreReplicaResidencyState;

/// A policy proposal to reclaim one exact physical replica observed in CoRE residency.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CoreReplicaEvictionProposal {
    /// Arena generation in which the target replica was observed.
    pub observed_generation: u64,
    /// Shared CoRE sequence at which the residency observation was made.
    pub observed_sequence: u64,
    /// Exact logical identity of the block selected by APP policy.
    pub block: LogicalBlockId,
    /// Exact physical replica selected for possible reclamation.
    pub location: ReplicaLocation,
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
            Self::GenerationMismatch {
                proposal,
                location,
            } => write!(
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
    use crate::{
        CoreReplicaLifecycleKind, CoreReplicaLifecycleOperation, CoreReplicaResidencyState,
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
}
