//! Generation- and sequence-fenced incremental APP projection of CoRE replicas.
//!
//! This directory is a metadata projection only. It never allocates, transfers, or evicts
//! physical storage; CoRE remains authoritative for committed physical lifecycle events.

use std::collections::{BTreeMap, BTreeSet};

use sgf_cache::{LogicalBlockId, ReplicaLocation};

fn location_generation(location: &ReplicaLocation) -> u64 {
    match location {
        ReplicaLocation::InstanceHbm { generation, .. }
        | ReplicaLocation::Host { generation, .. } => *generation,
        ReplicaLocation::TensorFoldVulkan {
            arena_generation, ..
        } => *arena_generation,
    }
}

/// A committed physical replica lifecycle operation observed from one ordered CoRE stream.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CoreReplicaLifecycleOperation {
    /// Arena generation that owns the physical location.
    pub arena_generation: u64,
    /// Strictly increasing sequence in the authoritative CoRE event stream.
    pub sequence: u64,
    /// Exact logical identity of the block.
    pub block: LogicalBlockId,
    /// Exact physical identity affected by this operation.
    pub location: ReplicaLocation,
    /// Whether this operation publishes or retires the named replica.
    pub kind: CoreReplicaLifecycleKind,
}

/// Physical replica lifecycle operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CoreReplicaLifecycleKind {
    /// Make this exact physical replica visible in the APP projection.
    Publish,
    /// Remove only this exact physical replica from the APP projection.
    Retire,
}

/// Result of applying one operation to the APP replica projection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CoreReplicaLifecycleOutcome {
    /// A new physical replica was inserted.
    Published,
    /// The named physical replica was removed; other replicas are preserved.
    Retired,
    /// The operation was already applied exactly at this sequence.
    Idempotent,
    /// The requested state was already true, but this newer event was accepted.
    Noop,
}

/// Rejection reason for a malformed, stale, or conflicting lifecycle operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CoreReplicaLifecycleError {
    /// The operation belongs to an older arena generation.
    StaleGeneration { current: u64, observed: u64 },
    /// The operation sequence precedes the last accepted sequence.
    StaleSequence { current: u64, observed: u64 },
    /// A different operation claims the latest accepted sequence.
    ConflictingSequence { sequence: u64 },
    /// The physical location embeds a generation different from the operation.
    GenerationMismatch { operation: u64, location: u64 },
}

impl std::fmt::Display for CoreReplicaLifecycleError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::StaleGeneration { current, observed } => write!(
                formatter,
                "CoRE generation {observed} is older than active generation {current}"
            ),
            Self::StaleSequence { current, observed } => write!(
                formatter,
                "CoRE sequence {observed} is older than accepted sequence {current}"
            ),
            Self::ConflictingSequence { sequence } => write!(
                formatter,
                "different replica operations claim CoRE sequence {sequence}"
            ),
            Self::GenerationMismatch {
                operation,
                location,
            } => write!(
                formatter,
                "operation generation {operation} does not match location generation {location}"
            ),
        }
    }
}

impl std::error::Error for CoreReplicaLifecycleError {}

/// APP-side multi-replica projection driven by one serialized authoritative CoRE stream.
///
/// The projection preserves exact logical identities and all physical replicas. It is not
/// an allocator API and must only receive operations after CoRE has committed them.
#[derive(Clone, Debug, Default)]
pub struct CoreReplicaLifecycleDirectory {
    generation: Option<u64>,
    last_sequence: Option<u64>,
    last_operation: Option<CoreReplicaLifecycleOperation>,
    replicas: BTreeMap<LogicalBlockId, BTreeSet<ReplicaLocation>>,
}

impl CoreReplicaLifecycleDirectory {
    /// Creates an empty directory.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the active arena generation.
    #[must_use]
    pub const fn generation(&self) -> Option<u64> {
        self.generation
    }

    /// Returns the last accepted event sequence in the active generation.
    #[must_use]
    pub const fn last_sequence(&self) -> Option<u64> {
        self.last_sequence
    }

    /// Returns all exact physical replicas currently projected for a logical block.
    #[must_use]
    pub fn replicas_for(&self, block: &LogicalBlockId) -> Option<&BTreeSet<ReplicaLocation>> {
        self.replicas.get(block)
    }

    /// Returns the number of logical blocks with at least one physical replica.
    #[must_use]
    pub fn logical_blocks(&self) -> usize {
        self.replicas.len()
    }

    /// Returns the total number of projected physical replicas.
    #[must_use]
    pub fn physical_replicas(&self) -> usize {
        self.replicas.values().map(BTreeSet::len).sum()
    }

    /// Applies one already-committed CoRE lifecycle operation atomically.
    ///
    /// An exact replay of the most recently accepted operation is idempotent. A different
    /// operation at the same sequence, a stale sequence/generation, or inconsistent location
    /// generation is rejected without changing either the projection or its fencing cursor.
    /// A newer generation invalidates all replicas from older generations.
    ///
    /// # Errors
    ///
    /// Returns a fencing or metadata error when the operation cannot be safely applied.
    pub fn apply(
        &mut self,
        operation: &CoreReplicaLifecycleOperation,
    ) -> Result<CoreReplicaLifecycleOutcome, CoreReplicaLifecycleError> {
        let embedded_generation = location_generation(&operation.location);
        if embedded_generation != operation.arena_generation {
            return Err(CoreReplicaLifecycleError::GenerationMismatch {
                operation: operation.arena_generation,
                location: embedded_generation,
            });
        }

        let generation_changed = match self.generation {
            Some(current) if operation.arena_generation < current => {
                return Err(CoreReplicaLifecycleError::StaleGeneration {
                    current,
                    observed: operation.arena_generation,
                });
            }
            Some(current) => operation.arena_generation > current,
            None => true,
        };

        if !generation_changed && let Some(current) = self.last_sequence {
            if operation.sequence < current {
                return Err(CoreReplicaLifecycleError::StaleSequence {
                    current,
                    observed: operation.sequence,
                });
            }
            if operation.sequence == current && self.last_operation.as_ref() == Some(operation) {
                return Ok(CoreReplicaLifecycleOutcome::Idempotent);
            }
            if operation.sequence == current {
                return Err(CoreReplicaLifecycleError::ConflictingSequence {
                    sequence: operation.sequence,
                });
            }
        }

        // All validation is complete. Mutations below cannot fail.
        if generation_changed {
            self.replicas.clear();
        }
        let replicas = self.replicas.entry(operation.block).or_default();
        let outcome = match operation.kind {
            CoreReplicaLifecycleKind::Publish => {
                if replicas.insert(operation.location.clone()) {
                    CoreReplicaLifecycleOutcome::Published
                } else {
                    CoreReplicaLifecycleOutcome::Noop
                }
            }
            CoreReplicaLifecycleKind::Retire => {
                if replicas.remove(&operation.location) {
                    CoreReplicaLifecycleOutcome::Retired
                } else {
                    CoreReplicaLifecycleOutcome::Noop
                }
            }
        };
        if replicas.is_empty() {
            self.replicas.remove(&operation.block);
        }

        self.generation = Some(operation.arena_generation);
        self.last_sequence = Some(operation.sequence);
        self.last_operation = Some(operation.clone());
        Ok(outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sgf_cache::{Digest, NamespaceDigest};

    fn block(value: u8) -> LogicalBlockId {
        LogicalBlockId {
            namespace: NamespaceDigest(Digest([1; 32])),
            prefix_digest: Digest([value; 32]),
        }
    }

    fn location(instance: u32, allocation: u64, generation: u64) -> ReplicaLocation {
        ReplicaLocation::InstanceHbm {
            instance,
            allocation,
            generation,
        }
    }

    fn operation(
        generation: u64,
        sequence: u64,
        block: LogicalBlockId,
        location: ReplicaLocation,
        kind: CoreReplicaLifecycleKind,
    ) -> CoreReplicaLifecycleOperation {
        CoreReplicaLifecycleOperation {
            arena_generation: generation,
            sequence,
            block,
            location,
            kind,
        }
    }

    #[test]
    fn retiring_one_replica_preserves_sibling_replica() {
        let key = block(1);
        let first = location(0, 10, 4);
        let second = location(1, 11, 4);
        let mut directory = CoreReplicaLifecycleDirectory::new();
        assert_eq!(
            directory.apply(&operation(
                4,
                1,
                key,
                first.clone(),
                CoreReplicaLifecycleKind::Publish
            )),
            Ok(CoreReplicaLifecycleOutcome::Published)
        );
        assert_eq!(
            directory.apply(&operation(
                4,
                2,
                key,
                second.clone(),
                CoreReplicaLifecycleKind::Publish
            )),
            Ok(CoreReplicaLifecycleOutcome::Published)
        );
        assert_eq!(
            directory.apply(&operation(
                4,
                3,
                key,
                first.clone(),
                CoreReplicaLifecycleKind::Retire
            )),
            Ok(CoreReplicaLifecycleOutcome::Retired)
        );
        assert_eq!(
            directory.replicas_for(&key),
            Some(&BTreeSet::from([second]))
        );
        assert_eq!(directory.logical_blocks(), 1);
        assert_eq!(directory.physical_replicas(), 1);
    }

    #[test]
    fn exact_replay_is_idempotent_and_conflicting_sequence_is_atomic() {
        let key = block(2);
        let copy = location(0, 20, 4);
        let accepted = operation(4, 7, key, copy.clone(), CoreReplicaLifecycleKind::Publish);
        let mut directory = CoreReplicaLifecycleDirectory::new();
        assert_eq!(
            directory.apply(&accepted),
            Ok(CoreReplicaLifecycleOutcome::Published)
        );
        assert_eq!(
            directory.apply(&accepted),
            Ok(CoreReplicaLifecycleOutcome::Idempotent)
        );
        let conflict = operation(4, 7, key, copy.clone(), CoreReplicaLifecycleKind::Retire);
        assert_eq!(
            directory.apply(&conflict),
            Err(CoreReplicaLifecycleError::ConflictingSequence { sequence: 7 })
        );
        assert_eq!(directory.replicas_for(&key), Some(&BTreeSet::from([copy])));
        assert_eq!(directory.last_sequence(), Some(7));
    }

    #[test]
    fn stale_sequence_and_generation_leave_state_unchanged() {
        let key = block(3);
        let copy = location(0, 30, 4);
        let mut directory = CoreReplicaLifecycleDirectory::new();
        directory
            .apply(&operation(
                4,
                5,
                key,
                copy.clone(),
                CoreReplicaLifecycleKind::Publish,
            ))
            .unwrap();
        assert_eq!(
            directory.apply(&operation(
                4,
                4,
                key,
                copy.clone(),
                CoreReplicaLifecycleKind::Retire
            )),
            Err(CoreReplicaLifecycleError::StaleSequence {
                current: 5,
                observed: 4
            })
        );
        assert_eq!(
            directory.apply(&operation(
                3,
                99,
                key,
                location(0, 30, 3),
                CoreReplicaLifecycleKind::Retire
            )),
            Err(CoreReplicaLifecycleError::StaleGeneration {
                current: 4,
                observed: 3
            })
        );
        assert_eq!(directory.replicas_for(&key), Some(&BTreeSet::from([copy])));
        assert_eq!(directory.last_sequence(), Some(5));
    }

    #[test]
    fn generation_rollover_clears_old_replicas_before_new_publish() {
        let key = block(4);
        let old = location(0, 40, 4);
        let new = location(0, 40, 5);
        let mut directory = CoreReplicaLifecycleDirectory::new();
        directory
            .apply(&operation(
                4,
                90,
                key,
                old,
                CoreReplicaLifecycleKind::Publish,
            ))
            .unwrap();
        assert_eq!(
            directory.apply(&operation(
                5,
                1,
                key,
                new.clone(),
                CoreReplicaLifecycleKind::Publish
            )),
            Ok(CoreReplicaLifecycleOutcome::Published)
        );
        assert_eq!(directory.replicas_for(&key), Some(&BTreeSet::from([new])));
        assert_eq!(directory.last_sequence(), Some(1));
    }

    #[test]
    fn mismatched_location_generation_is_rejected_without_mutation() {
        let key = block(5);
        let mut directory = CoreReplicaLifecycleDirectory::new();
        assert_eq!(
            directory.apply(&operation(
                4,
                1,
                key,
                location(0, 50, 3),
                CoreReplicaLifecycleKind::Publish
            )),
            Err(CoreReplicaLifecycleError::GenerationMismatch {
                operation: 4,
                location: 3
            })
        );
        assert_eq!(directory.generation(), None);
        assert_eq!(directory.last_sequence(), None);
        assert_eq!(directory.logical_blocks(), 0);
    }

    #[test]
    fn retiring_missing_replica_is_a_noop_but_advances_ordered_stream() {
        let key = block(6);
        let copy = location(0, 60, 4);
        let mut directory = CoreReplicaLifecycleDirectory::new();
        assert_eq!(
            directory.apply(&operation(
                4,
                1,
                key,
                copy,
                CoreReplicaLifecycleKind::Retire
            )),
            Ok(CoreReplicaLifecycleOutcome::Noop)
        );
        assert_eq!(directory.generation(), Some(4));
        assert_eq!(directory.last_sequence(), Some(1));
        assert_eq!(directory.logical_blocks(), 0);
    }
}
