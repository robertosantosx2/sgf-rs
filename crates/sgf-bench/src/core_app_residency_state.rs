//! Unified APP-side projection for CoRE snapshots and committed lifecycle events.
//!
//! Both input paths share one generation/sequence fence. This is metadata-only: it does not
//! allocate, transfer, promote, or evict physical storage.
use std::collections::{BTreeMap, BTreeSet};

use sgf_cache::{LogicalBlockId, ReplicaLocation};

use crate::core_app_replica_lifecycle::{CoreReplicaLifecycleKind, CoreReplicaLifecycleOperation};
use crate::core_app_residency::CoreResidencySnapshot;

fn location_generation(location: &ReplicaLocation) -> u64 {
    match location {
        ReplicaLocation::InstanceHbm { generation, .. }
        | ReplicaLocation::Host { generation, .. } => *generation,
        ReplicaLocation::TensorFoldVulkan {
            arena_generation, ..
        } => *arena_generation,
    }
}

/// Why a snapshot or lifecycle event was rejected by the shared fence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CoreReplicaResidencyError {
    /// Input belongs to an older arena generation.
    StaleGeneration { current: u64, observed: u64 },
    /// Input sequence precedes the shared cursor.
    StaleSequence { current: u64, observed: u64 },
    /// Different inputs claim the same generation and sequence.
    ConflictingSequence { sequence: u64 },
    /// Snapshot coverage is not strictly ordered and unique.
    InvalidCoverage,
    /// Snapshot contains a replica outside coverage or inconsistent metadata.
    InvalidSnapshotReplica,
    /// Incremental operation location generation differs from its arena generation.
    GenerationMismatch { operation: u64, location: u64 },
}

impl std::fmt::Display for CoreReplicaResidencyError {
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
            Self::ConflictingSequence { sequence } => {
                write!(formatter, "different CoRE inputs claim sequence {sequence}")
            }
            Self::InvalidCoverage => {
                formatter.write_str("CoRE snapshot coverage is not strictly ordered and unique")
            }
            Self::InvalidSnapshotReplica => {
                formatter.write_str("CoRE snapshot contains an invalid replica observation")
            }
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

impl std::error::Error for CoreReplicaResidencyError {}

/// Outcome of applying a snapshot to the unified projection.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CoreResidencySnapshotOutcome {
    /// Number of replicas newly visible.
    pub replicas_added: usize,
    /// Number of replicas removed.
    pub replicas_removed: usize,
    /// Number of replicas retained.
    pub replicas_unchanged: usize,
    /// Whether a new generation invalidated the previous projection.
    pub generation_changed: bool,
    /// Whether this exact snapshot was replayed.
    pub idempotent: bool,
}

/// Outcome of applying an incremental lifecycle operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CoreResidencyEventOutcome {
    /// A physical replica became visible.
    Published,
    /// One physical replica was retired.
    Retired,
    /// The exact last event was replayed.
    Idempotent,
    /// Event was accepted but did not change the projection.
    Noop,
}

/// One shared, generation- and sequence-fenced APP projection.
///
/// Snapshots replace complete replica sets only for explicitly covered blocks. Incremental
/// events affect only their exact (logical block, physical location) pair. All accepted inputs
/// advance the same cursor, so a stale snapshot cannot overwrite newer lifecycle events.
#[derive(Clone, Debug, Default)]
pub struct CoreReplicaResidencyState {
    generation: Option<u64>,
    last_sequence: Option<u64>,
    last_snapshot: Option<CoreResidencySnapshot>,
    last_operation: Option<CoreReplicaLifecycleOperation>,
    replicas: BTreeMap<LogicalBlockId, BTreeSet<ReplicaLocation>>,
}

impl CoreReplicaResidencyState {
    /// Creates an empty unified projection.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Invalidates all generation-scoped APP residency after the runtime stops.
    ///
    /// A stopped runtime no longer owns valid physical handles. Resetting also clears
    /// the shared sequence cursor so a subsequent runtime generation starts cleanly.
    pub fn reset(&mut self) {
        self.generation = None;
        self.last_sequence = None;
        self.last_snapshot = None;
        self.last_operation = None;
        self.replicas.clear();
    }

    /// Returns the active arena generation.
    #[must_use]
    pub const fn generation(&self) -> Option<u64> {
        self.generation
    }

    /// Returns the shared accepted sequence cursor.
    #[must_use]
    pub const fn last_sequence(&self) -> Option<u64> {
        self.last_sequence
    }

    /// Returns the projected physical replicas for one logical block.
    #[must_use]
    pub fn replicas_for(&self, block: &LogicalBlockId) -> Option<&BTreeSet<ReplicaLocation>> {
        self.replicas.get(block)
    }

    /// Returns the number of logical blocks with at least one replica.
    #[must_use]
    pub fn logical_blocks(&self) -> usize {
        self.replicas.len()
    }

    /// Returns the total number of projected physical replicas.
    #[must_use]
    pub fn physical_replicas(&self) -> usize {
        self.replicas.values().map(BTreeSet::len).sum()
    }

    /// Applies a snapshot atomically, reconciling absence only inside its declared coverage.
    ///
    /// An exact snapshot replay at the current cursor is idempotent. Any other input at that
    /// sequence conflicts, including an incremental event. A snapshot older than an accepted
    /// event is rejected. A newer generation clears all old-generation replicas.
    pub fn reconcile_snapshot(
        &mut self,
        snapshot: &CoreResidencySnapshot,
    ) -> Result<CoreResidencySnapshotOutcome, CoreReplicaResidencyError> {
        if snapshot.observed_blocks.windows(2).any(|w| w[0] >= w[1]) {
            return Err(CoreReplicaResidencyError::InvalidCoverage);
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
                || location_generation(&replica.location) != snapshot.arena_generation
                || !covered.contains(&replica.block)
            {
                return Err(CoreReplicaResidencyError::InvalidSnapshotReplica);
            }
            observed
                .entry(replica.block)
                .or_default()
                .insert(replica.location.clone());
        }

        let generation_changed = match self.generation {
            Some(current) if snapshot.arena_generation < current => {
                return Err(CoreReplicaResidencyError::StaleGeneration {
                    current,
                    observed: snapshot.arena_generation,
                });
            }
            Some(current) => snapshot.arena_generation > current,
            None => true,
        };
        match (generation_changed, self.last_sequence) {
            (false, Some(current)) if snapshot.observed_at_sequence < current => {
                return Err(CoreReplicaResidencyError::StaleSequence {
                    current,
                    observed: snapshot.observed_at_sequence,
                });
            }
            (false, Some(current)) if snapshot.observed_at_sequence == current => {
                if self.last_snapshot.as_ref() == Some(snapshot) {
                    return Ok(CoreResidencySnapshotOutcome {
                        idempotent: true,
                        ..Default::default()
                    });
                }
                return Err(CoreReplicaResidencyError::ConflictingSequence { sequence: current });
            }
            _ => {}
        }

        let mut next = if generation_changed {
            BTreeMap::new()
        } else {
            self.replicas.clone()
        };
        let mut outcome = CoreResidencySnapshotOutcome {
            generation_changed,
            replicas_removed: if generation_changed {
                self.physical_replicas()
            } else {
                0
            },
            ..Default::default()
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
        self.last_sequence = Some(snapshot.observed_at_sequence);
        self.last_snapshot = Some(snapshot.clone());
        self.last_operation = None;
        Ok(outcome)
    }

    /// Applies one already-committed CoRE lifecycle event using the same snapshot cursor.
    ///
    /// A generation's first accepted observation may be either a confirmed event or a snapshot.
    /// After a snapshot at sequence S, events must have sequence greater than S.
    pub fn apply_event(
        &mut self,
        operation: &CoreReplicaLifecycleOperation,
    ) -> Result<CoreResidencyEventOutcome, CoreReplicaResidencyError> {
        let embedded = location_generation(&operation.location);
        if embedded != operation.arena_generation {
            return Err(CoreReplicaResidencyError::GenerationMismatch {
                operation: operation.arena_generation,
                location: embedded,
            });
        }
        let generation_changed = match self.generation {
            Some(current) if operation.arena_generation < current => {
                return Err(CoreReplicaResidencyError::StaleGeneration {
                    current,
                    observed: operation.arena_generation,
                });
            }
            Some(current) => operation.arena_generation > current,
            None => true,
        };
        match (generation_changed, self.last_sequence) {
            (false, Some(current)) if operation.sequence < current => {
                return Err(CoreReplicaResidencyError::StaleSequence {
                    current,
                    observed: operation.sequence,
                });
            }
            (false, Some(current)) if operation.sequence == current => {
                if self.last_operation.as_ref() == Some(operation) {
                    return Ok(CoreResidencyEventOutcome::Idempotent);
                }
                return Err(CoreReplicaResidencyError::ConflictingSequence { sequence: current });
            }
            _ => {}
        }
        if generation_changed {
            self.replicas.clear();
        }
        let replicas = self.replicas.entry(operation.block).or_default();
        let outcome = match operation.kind {
            CoreReplicaLifecycleKind::Publish => {
                if replicas.insert(operation.location.clone()) {
                    CoreResidencyEventOutcome::Published
                } else {
                    CoreResidencyEventOutcome::Noop
                }
            }
            CoreReplicaLifecycleKind::Retire => {
                if replicas.remove(&operation.location) {
                    CoreResidencyEventOutcome::Retired
                } else {
                    CoreResidencyEventOutcome::Noop
                }
            }
        };
        if replicas.is_empty() {
            self.replicas.remove(&operation.block);
        }
        self.generation = Some(operation.arena_generation);
        self.last_sequence = Some(operation.sequence);
        self.last_snapshot = None;
        self.last_operation = Some(operation.clone());
        Ok(outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_app_residency::CoreReplicaObservation;
    use sgf_cache::{Digest, NamespaceDigest};

    fn block(n: u8) -> LogicalBlockId {
        LogicalBlockId {
            namespace: NamespaceDigest(Digest([1; 32])),
            prefix_digest: Digest([n; 32]),
        }
    }
    fn location(n: u64, generation: u64) -> ReplicaLocation {
        ReplicaLocation::InstanceHbm {
            instance: 0,
            allocation: n,
            generation,
        }
    }
    fn snapshot(
        generation: u64,
        sequence: u64,
        blocks: Vec<LogicalBlockId>,
        replicas: Vec<(LogicalBlockId, ReplicaLocation)>,
    ) -> CoreResidencySnapshot {
        CoreResidencySnapshot {
            arena_generation: generation,
            observed_at_sequence: sequence,
            observed_blocks: blocks,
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
    fn event(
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
    fn snapshot_then_event_then_snapshot_share_one_cursor() {
        let key = block(1);
        let first = location(1, 4);
        let second = location(2, 4);
        let mut state = CoreReplicaResidencyState::new();
        state
            .reconcile_snapshot(&snapshot(4, 5, vec![key], vec![(key, first.clone())]))
            .unwrap();
        assert_eq!(
            state.apply_event(&event(
                4,
                6,
                key,
                second.clone(),
                CoreReplicaLifecycleKind::Publish
            )),
            Ok(CoreResidencyEventOutcome::Published)
        );
        assert_eq!(
            state.reconcile_snapshot(&snapshot(4, 5, vec![key], vec![(key, first.clone())])),
            Err(CoreReplicaResidencyError::StaleSequence {
                current: 6,
                observed: 5
            })
        );
        assert_eq!(
            state.replicas_for(&key),
            Some(&BTreeSet::from([first, second]))
        );
    }

    #[test]
    fn event_then_stale_snapshot_is_rejected_atomically() {
        let key = block(2);
        let copy = location(3, 4);
        let mut state = CoreReplicaResidencyState::new();
        state
            .apply_event(&event(
                4,
                8,
                key,
                copy.clone(),
                CoreReplicaLifecycleKind::Publish,
            ))
            .unwrap();
        assert_eq!(
            state.reconcile_snapshot(&snapshot(4, 7, vec![key], vec![])),
            Err(CoreReplicaResidencyError::StaleSequence {
                current: 8,
                observed: 7
            })
        );
        assert_eq!(state.replicas_for(&key), Some(&BTreeSet::from([copy])));
    }

    #[test]
    fn same_sequence_snapshot_replay_is_idempotent_but_event_conflicts() {
        let key = block(3);
        let copy = location(4, 4);
        let accepted = snapshot(4, 9, vec![key], vec![(key, copy.clone())]);
        let mut state = CoreReplicaResidencyState::new();
        state.reconcile_snapshot(&accepted).unwrap();
        assert!(state.reconcile_snapshot(&accepted).unwrap().idempotent);
        assert_eq!(
            state.apply_event(&event(
                4,
                9,
                key,
                copy.clone(),
                CoreReplicaLifecycleKind::Retire
            )),
            Err(CoreReplicaResidencyError::ConflictingSequence { sequence: 9 })
        );
        assert_eq!(state.replicas_for(&key), Some(&BTreeSet::from([copy])));
    }

    #[test]
    fn snapshot_coverage_and_event_retirement_preserve_sibling_replicas() {
        let covered = block(4);
        let outside = block(5);
        let a = location(5, 4);
        let b = location(6, 4);
        let other = location(7, 4);
        let mut state = CoreReplicaResidencyState::new();
        state
            .reconcile_snapshot(&snapshot(
                4,
                1,
                vec![covered, outside],
                vec![
                    (covered, a.clone()),
                    (covered, b.clone()),
                    (outside, other.clone()),
                ],
            ))
            .unwrap();
        state
            .reconcile_snapshot(&snapshot(4, 2, vec![covered], vec![]))
            .unwrap();
        assert!(state.replicas_for(&covered).is_none());
        assert_eq!(state.replicas_for(&outside), Some(&BTreeSet::from([other])));
        state
            .apply_event(&event(
                4,
                3,
                outside,
                location(8, 4),
                CoreReplicaLifecycleKind::Publish,
            ))
            .unwrap();
        state
            .apply_event(&event(
                4,
                4,
                outside,
                location(8, 4),
                CoreReplicaLifecycleKind::Retire,
            ))
            .unwrap();
        assert_eq!(
            state.replicas_for(&outside),
            Some(&BTreeSet::from([location(7, 4)]))
        );
    }

    #[test]
    fn generation_rollover_and_invalid_inputs_are_atomic() {
        let key = block(6);
        let old = location(9, 4);
        let new = location(9, 5);
        let mut state = CoreReplicaResidencyState::new();
        state
            .reconcile_snapshot(&snapshot(4, 50, vec![key], vec![(key, old)]))
            .unwrap();
        assert_eq!(
            state.apply_event(&event(
                5,
                1,
                key,
                new.clone(),
                CoreReplicaLifecycleKind::Publish
            )),
            Ok(CoreResidencyEventOutcome::Published)
        );
        assert_eq!(state.replicas_for(&key), Some(&BTreeSet::from([new])));
        let before = state.physical_replicas();
        let malformed = snapshot(5, 2, vec![key, key], vec![]);
        assert_eq!(
            state.reconcile_snapshot(&malformed),
            Err(CoreReplicaResidencyError::InvalidCoverage)
        );
        assert_eq!(state.physical_replicas(), before);
        assert_eq!(state.last_sequence(), Some(1));
    }
}
