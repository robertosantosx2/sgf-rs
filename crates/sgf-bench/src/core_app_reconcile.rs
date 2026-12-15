//! Generation-fenced reconciliation of read-only CoRE residency snapshots.
//!
//! This projection is deliberately separate from TieredCache: it tracks exact physical
//! replicas but does not allocate, transfer, promote, or evict any physical storage.

use std::collections::{BTreeMap, BTreeSet};

use sgf_cache::{LogicalBlockId, ReplicaLocation};

use crate::core_app_residency::CoreResidencySnapshot;

fn replica_generation(location: &ReplicaLocation) -> u64 {
    match location {
        ReplicaLocation::InstanceHbm { generation, .. }
        | ReplicaLocation::Host { generation, .. } => *generation,
        ReplicaLocation::TensorFoldVulkan {
            arena_generation, ..
        } => *arena_generation,
    }
}

/// Invalid or stale input rejected by the APP residency projection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CoreResidencyReconcileError {
    /// A snapshot belongs to an older CoRE arena generation.
    StaleGeneration { current: u64, observed: u64 },
    /// A snapshot sequence precedes the last accepted sequence in this generation.
    StaleSequence { current: u64, observed: u64 },
    /// Two different snapshots claim the same generation and event sequence.
    ConflictingSequence { sequence: u64 },
    /// The coverage set is not strictly ordered and unique.
    InvalidCoverage,
    /// A replica is outside the declared coverage or has inconsistent fencing metadata.
    InvalidReplicaObservation,
}

impl std::fmt::Display for CoreResidencyReconcileError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::StaleGeneration { current, observed } => write!(
                formatter,
                "CoRE arena generation {observed} is older than current generation {current}"
            ),
            Self::StaleSequence { current, observed } => write!(
                formatter,
                "CoRE sequence {observed} is older than current sequence {current}"
            ),
            Self::ConflictingSequence { sequence } => write!(
                formatter,
                "different CoRE snapshots claim the same sequence {sequence}"
            ),
            Self::InvalidCoverage => formatter.write_str(
                "CoRE snapshot coverage must be strictly ordered and contain no duplicates",
            ),
            Self::InvalidReplicaObservation => formatter.write_str(
                "CoRE replica observation is outside coverage or has inconsistent fencing metadata",
            ),
        }
    }
}

impl std::error::Error for CoreResidencyReconcileError {}

/// Summary of one successfully applied snapshot.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CoreResidencyReconcileOutcome {
    /// Number of newly visible physical replicas.
    pub replicas_added: usize,
    /// Number of physical replicas removed within explicitly covered blocks.
    pub replicas_removed: usize,
    /// Number of replicas retained unchanged.
    pub replicas_unchanged: usize,
    /// Whether a newer arena generation replaced the previous projection.
    pub generation_changed: bool,
    /// Whether this was an idempotent replay of the current snapshot.
    pub idempotent: bool,
}

/// APP-side, read-only projection of the latest accepted CoRE residency snapshot.
///
/// Each logical block maps to a set of exact physical locations. An empty set is represented
/// by absence from the map; only blocks in a snapshot's explicit coverage may be removed.
#[derive(Clone, Debug, Default)]
pub struct CoreResidencyReconciler {
    generation: Option<u64>,
    last_sequence: u64,
    last_snapshot: Option<CoreResidencySnapshot>,
    replicas: BTreeMap<LogicalBlockId, BTreeSet<ReplicaLocation>>,
}

impl CoreResidencyReconciler {
    /// Creates an empty projection.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the active arena generation, if a snapshot has been accepted.
    #[must_use]
    pub const fn generation(&self) -> Option<u64> {
        self.generation
    }

    /// Returns the latest accepted CoRE event sequence.
    #[must_use]
    pub const fn last_sequence(&self) -> Option<u64> {
        if self.generation.is_some() {
            Some(self.last_sequence)
        } else {
            None
        }
    }

    /// Returns all currently projected physical replicas for one logical block.
    #[must_use]
    pub fn replicas_for(&self, block: &LogicalBlockId) -> Option<&BTreeSet<ReplicaLocation>> {
        self.replicas.get(block)
    }

    /// Returns the number of logical blocks with at least one projected replica.
    #[must_use]
    pub fn logical_blocks(&self) -> usize {
        self.replicas.len()
    }

    /// Applies a CoRE snapshot atomically to the read-only APP projection.
    ///
    /// Blocks outside `observed_blocks` are untouched. For each covered block, its complete
    /// replica set is replaced by the snapshot's set, including removal when no replicas are
    /// reported. A newer arena generation clears all old-generation replicas before applying
    /// the new snapshot. Reapplying the exact current snapshot is a no-op.
    ///
    /// # Errors
    ///
    /// Rejects stale generations/sequences, conflicting snapshots at the same sequence,
    /// malformed coverage, or replica observations whose generation/sequence does not match
    /// the enclosing snapshot. Rejection leaves the projection unchanged.
    pub fn reconcile(
        &mut self,
        snapshot: &CoreResidencySnapshot,
    ) -> Result<CoreResidencyReconcileOutcome, CoreResidencyReconcileError> {
        if snapshot
            .observed_blocks
            .windows(2)
            .any(|pair| pair[0] >= pair[1])
        {
            return Err(CoreResidencyReconcileError::InvalidCoverage);
        }

        let covered = snapshot
            .observed_blocks
            .iter()
            .copied()
            .collect::<BTreeSet<_>>();
        let mut observed = BTreeMap::<LogicalBlockId, BTreeSet<ReplicaLocation>>::new();
        for replica in &snapshot.replicas {
            if replica.arena_generation != snapshot.arena_generation
                || replica.observed_at_sequence != snapshot.observed_at_sequence
                || replica_generation(&replica.location) != snapshot.arena_generation
                || !covered.contains(&replica.block)
            {
                return Err(CoreResidencyReconcileError::InvalidReplicaObservation);
            }
            observed
                .entry(replica.block)
                .or_default()
                .insert(replica.location.clone());
        }

        let generation_changed = match self.generation {
            Some(current) if snapshot.arena_generation < current => {
                return Err(CoreResidencyReconcileError::StaleGeneration {
                    current,
                    observed: snapshot.arena_generation,
                });
            }
            Some(current) if snapshot.arena_generation == current => false,
            Some(_) => true,
            None => true,
        };

        if !generation_changed {
            if snapshot.observed_at_sequence < self.last_sequence {
                return Err(CoreResidencyReconcileError::StaleSequence {
                    current: self.last_sequence,
                    observed: snapshot.observed_at_sequence,
                });
            }
            if snapshot.observed_at_sequence == self.last_sequence {
                if self.last_snapshot.as_ref() == Some(snapshot) {
                    return Ok(CoreResidencyReconcileOutcome {
                        generation_changed: false,
                        idempotent: true,
                        ..CoreResidencyReconcileOutcome::default()
                    });
                }
                return Err(CoreResidencyReconcileError::ConflictingSequence {
                    sequence: snapshot.observed_at_sequence,
                });
            }
        }

        let mut next = if generation_changed {
            BTreeMap::new()
        } else {
            self.replicas.clone()
        };
        let mut outcome = CoreResidencyReconcileOutcome {
            generation_changed,
            replicas_removed: if generation_changed {
                self.replicas.values().map(BTreeSet::len).sum()
            } else {
                0
            },
            ..CoreResidencyReconcileOutcome::default()
        };

        for block in &snapshot.observed_blocks {
            let previous = next.remove(block).unwrap_or_default();
            let current = observed.remove(block).unwrap_or_default();
            outcome.replicas_added += current.difference(&previous).count();
            outcome.replicas_removed += previous.difference(&current).count();
            outcome.replicas_unchanged += current.intersection(&previous).count();
            if !current.is_empty() {
                next.insert(*block, current);
            }
        }

        self.replicas = next;
        self.generation = Some(snapshot.arena_generation);
        self.last_sequence = snapshot.observed_at_sequence;
        self.last_snapshot = Some(snapshot.clone());
        Ok(outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_app_residency::CoreReplicaObservation;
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

    fn snapshot(
        generation: u64,
        sequence: u64,
        observed_blocks: Vec<LogicalBlockId>,
        replicas: Vec<(LogicalBlockId, ReplicaLocation)>,
    ) -> CoreResidencySnapshot {
        CoreResidencySnapshot {
            arena_generation: generation,
            observed_at_sequence: sequence,
            observed_blocks,
            replicas: replicas
                .into_iter()
                .map(|(block, location)| CoreReplicaObservation {
                    block,
                    location,
                    arena_generation: generation,
                    observed_at_sequence: sequence,
                })
                .collect(),
        }
    }

    #[test]
    fn keeps_multiple_physical_replicas_for_one_logical_block() {
        let key = block(1);
        let first = location(0, 10, 4);
        let second = location(1, 11, 4);
        let mut projection = CoreResidencyReconciler::new();

        let result = projection
            .reconcile(&snapshot(
                4,
                1,
                vec![key],
                vec![(key, first.clone()), (key, second.clone())],
            ))
            .unwrap();

        assert_eq!(result.replicas_added, 2);
        assert_eq!(
            projection.replicas_for(&key).unwrap(),
            &BTreeSet::from([first, second])
        );
    }

    #[test]
    fn updates_only_covered_blocks_and_removes_confirmed_absence() {
        let first = block(1);
        let second = block(2);
        let first_copy = location(0, 10, 4);
        let second_copy = location(1, 20, 4);
        let mut projection = CoreResidencyReconciler::new();
        projection
            .reconcile(&snapshot(
                4,
                1,
                vec![first, second],
                vec![(first, first_copy.clone()), (second, second_copy.clone())],
            ))
            .unwrap();

        let result = projection
            .reconcile(&snapshot(4, 2, vec![first], vec![]))
            .unwrap();

        assert_eq!(result.replicas_removed, 1);
        assert!(projection.replicas_for(&first).is_none());
        assert_eq!(
            projection.replicas_for(&second).unwrap(),
            &BTreeSet::from([second_copy])
        );
    }

    #[test]
    fn exact_replay_is_idempotent_but_conflicting_same_sequence_is_rejected() {
        let key = block(3);
        let copy = location(0, 30, 4);
        let accepted = snapshot(4, 7, vec![key], vec![(key, copy.clone())]);
        let mut projection = CoreResidencyReconciler::new();
        projection.reconcile(&accepted).unwrap();

        let repeated = projection.reconcile(&accepted).unwrap();
        assert!(repeated.idempotent);
        assert_eq!(repeated.replicas_added, 0);

        let conflicting = snapshot(4, 7, vec![key], vec![]);
        assert_eq!(
            projection.reconcile(&conflicting),
            Err(CoreResidencyReconcileError::ConflictingSequence { sequence: 7 })
        );
        assert_eq!(
            projection.replicas_for(&key).unwrap(),
            &BTreeSet::from([copy])
        );
    }

    #[test]
    fn stale_sequence_and_generation_are_rejected_without_mutation() {
        let key = block(4);
        let copy = location(0, 40, 4);
        let mut projection = CoreResidencyReconciler::new();
        projection
            .reconcile(&snapshot(4, 5, vec![key], vec![(key, copy.clone())]))
            .unwrap();

        assert_eq!(
            projection.reconcile(&snapshot(4, 4, vec![key], vec![])),
            Err(CoreResidencyReconcileError::StaleSequence {
                current: 5,
                observed: 4
            })
        );
        assert_eq!(
            projection.reconcile(&snapshot(3, 99, vec![key], vec![])),
            Err(CoreResidencyReconcileError::StaleGeneration {
                current: 4,
                observed: 3
            })
        );
        assert_eq!(
            projection.replicas_for(&key).unwrap(),
            &BTreeSet::from([copy])
        );
    }

    #[test]
    fn newer_generation_discards_old_replicas_and_rejects_old_generation_replay() {
        let key = block(5);
        let old_copy = location(0, 50, 4);
        let new_copy = location(0, 50, 5);
        let mut projection = CoreResidencyReconciler::new();
        projection
            .reconcile(&snapshot(4, 10, vec![key], vec![(key, old_copy)]))
            .unwrap();

        let result = projection
            .reconcile(&snapshot(5, 1, vec![key], vec![(key, new_copy.clone())]))
            .unwrap();
        assert!(result.generation_changed);
        assert_eq!(result.replicas_added, 1);
        assert_eq!(result.replicas_removed, 1);
        assert_eq!(
            projection.replicas_for(&key).unwrap(),
            &BTreeSet::from([new_copy])
        );
        assert_eq!(projection.last_sequence(), Some(1));
    }

    #[test]
    fn malformed_replica_observation_is_rejected_atomically() {
        let key = block(6);
        let mut malformed = snapshot(4, 1, vec![key], vec![(key, location(0, 60, 4))]);
        malformed.replicas[0].observed_at_sequence = 0;
        let mut projection = CoreResidencyReconciler::new();

        assert_eq!(
            projection.reconcile(&malformed),
            Err(CoreResidencyReconcileError::InvalidReplicaObservation)
        );
        assert_eq!(projection.generation(), None);
        assert_eq!(projection.logical_blocks(), 0);

        let stale_location = snapshot(4, 1, vec![key], vec![(key, location(0, 60, 3))]);
        assert_eq!(
            projection.reconcile(&stale_location),
            Err(CoreResidencyReconcileError::InvalidReplicaObservation)
        );
        assert_eq!(projection.generation(), None);
    }
}
