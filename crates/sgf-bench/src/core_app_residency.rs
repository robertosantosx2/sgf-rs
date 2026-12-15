//! Read-only projection of authoritative CoRE replica snapshots for APP consumers.
//!
//! This module does not mutate TieredCache or claim that a physical transfer occurred.
//! It exposes exact, generation-scoped replica identities observed after CoRE validation.

use sgf_cache::{LogicalBlockId, ReplicaLocation, RuntimeEventProcessor};

/// One confirmed physical replica observed in the CoRE directory.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CoreReplicaObservation {
    /// Exact logical block identity, including compatibility namespace.
    pub block: LogicalBlockId,
    /// Exact physical replica identity and its allocation generation.
    pub location: ReplicaLocation,
    /// Active CoRE arena generation at observation time.
    pub arena_generation: u64,
    /// Event sequence supplied by the caller for deterministic ordering.
    pub observed_at_sequence: u64,
}

/// A point-in-time, deterministic view of selected CoRE logical blocks.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CoreResidencySnapshot {
    /// Active arena generation.
    pub arena_generation: u64,
    /// Last successfully applied CoRE event sequence represented by this view.
    pub observed_at_sequence: u64,
    /// Confirmed replicas, ordered by logical block and physical location.
    pub replicas: Vec<CoreReplicaObservation>,
}

/// Failure to construct a CoRE-to-APP observation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CoreResidencyObservationError {
    /// The CoRE processor has not accepted RuntimeStarted.
    RuntimeNotStarted,
    /// The supplied sequence is zero.
    ZeroObservationSequence,
}

impl std::fmt::Display for CoreResidencyObservationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RuntimeNotStarted => formatter.write_str("CoRE runtime is not started"),
            Self::ZeroObservationSequence => {
                formatter.write_str("observation sequence must be non-zero")
            }
        }
    }
}

impl std::error::Error for CoreResidencyObservationError {}

impl CoreResidencySnapshot {
    /// Captures exact confirmed replicas for the requested logical blocks.
    ///
    /// The caller must pass the sequence of the latest successfully applied event.
    /// This is a read-only projection: it performs no APP allocation, eviction, or transfer.
    ///
    /// # Errors
    ///
    /// Returns an error when CoRE has not started or the observation sequence is zero.
    pub fn capture(
        processor: &RuntimeEventProcessor,
        blocks: &[LogicalBlockId],
        observed_at_sequence: u64,
    ) -> Result<Self, CoreResidencyObservationError> {
        if observed_at_sequence == 0 {
            return Err(CoreResidencyObservationError::ZeroObservationSequence);
        }
        let arena_generation = processor
            .generation()
            .ok_or(CoreResidencyObservationError::RuntimeNotStarted)?;
        let mut replicas = Vec::new();
        for block in blocks {
            replicas.extend(processor.replicas_for(block).into_iter().map(|location| {
                CoreReplicaObservation {
                    block: *block,
                    location,
                    arena_generation,
                    observed_at_sequence,
                }
            }));
        }
        replicas.sort_by(|left, right| {
            left.block
                .cmp(&right.block)
                .then_with(|| left.location.cmp(&right.location))
        });
        Ok(Self {
            arena_generation,
            observed_at_sequence,
            replicas,
        })
    }
}
