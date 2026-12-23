//! Exact-KV identity, global residency directory and safe transfer transitions.
#![forbid(unsafe_code)]

pub mod event_replay;
pub use event_replay::{
    CorrelatedEvictionProposal, CorrelatedEvictionResponse, EventReplayError, EventReplayMetrics,
    RuntimeEventProcessor,
};
pub mod events;
pub mod tensorfold_projection;
pub use tensorfold_projection::{
    LogicalPage as TensorFoldLogicalPage, PageVersion as TensorFoldPageVersion,
    PoolEvent as TensorFoldPoolEvent, PoolEventEnvelope as TensorFoldPoolEventEnvelope,
    PoolIdentity as TensorFoldPoolIdentity, PoolProjection as TensorFoldPoolProjection,
    PoolSnapshot as TensorFoldPoolSnapshot, ProjectionError as TensorFoldProjectionError,
    ProjectionOutcome as TensorFoldProjectionOutcome, ReuseKind as TensorFoldReuseKind,
    SlotLifetime as TensorFoldSlotLifetime, project_core_replicas as project_tensorfold_replicas,
};
pub mod identity;
pub use events::{EVENT_PROTOCOL_VERSION, EventEnvelope, EventError, RuntimeEvent};
pub use identity::{
    CompatibilityManifest, DigestProvider, ManifestError, Parallelism, chained_prefix_digest,
};

use std::collections::{BTreeMap, BTreeSet};

/// Opaque 256-bit digest produced by a cryptographic implementation supplied by the runtime.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Digest(pub [u8; 32]);

/// Compatibility namespace digest for a canonical, versioned runtime manifest.
///
/// The caller must derive this digest from model, tokenizer/template, KV layout and dtype,
/// parallelism, RoPE, multimodal identity, runtime ABI, and tenant/security-domain metadata.
/// This crate deliberately does not provide a non-cryptographic substitute.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct NamespaceDigest(pub Digest);

/// Immutable exact-KV block identity, chained to its preceding prefix block.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct LogicalBlockId {
    /// Compatibility and tenant isolation namespace.
    pub namespace: NamespaceDigest,
    /// Cryptographic digest of this block and its canonical preceding-prefix digest.
    pub prefix_digest: Digest,
}

/// Physical copy of a logical block.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ReplicaLocation {
    /// HBM allocation owned by a serving instance.
    InstanceHbm {
        /// Serving-instance identifier that owns the allocation.
        instance: u32,
        /// Allocator-specific physical allocation identifier.
        allocation: u64,
        /// Allocation generation preventing stale-handle reuse.
        generation: u64,
    },
    /// Shared host-tier object.
    Host {
        /// Host-tier object identifier.
        object: u64,
        /// Object generation preventing stale identity reuse.
        generation: u64,
    },
    /// Exact TensorFold Vulkan paged-KV slot lifetime.
    ///
    /// All fields are preserved independently; this is deliberately not packed into
    /// allocation or generation. arena_generation is the SGF runtime generation
    /// used by the CoRE event protocol, while runtime_instance identifies the
    /// TensorFold runtime instance.
    TensorFoldVulkan {
        /// TensorFold runtime instance owning the pool.
        runtime_instance: u64,
        /// SGF arena generation used by the CoRE event protocol.
        arena_generation: u64,
        /// TensorFold pool identifier within the runtime instance.
        pool_id: u64,
        /// TensorFold pool construction generation.
        pool_generation: u64,
        /// Physical slot index within the pool.
        slot_index: u32,
        /// Slot lifetime generation distinguishing reuse of the index.
        slot_generation: u64,
    },
}

/// Directory record for one logical block and its physical copies.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DirectoryEntry {
    replicas: BTreeSet<ReplicaLocation>,
}

impl DirectoryEntry {
    /// Returns physical locations in deterministic order.
    pub fn replicas(&self) -> impl Iterator<Item = &ReplicaLocation> {
        self.replicas.iter()
    }

    /// Returns whether no verified physical copy is registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.replicas.is_empty()
    }
}

/// Deterministic in-memory directory model; not a distributed consistency protocol.
#[derive(Clone, Debug, Default)]
pub struct ResidencyDirectory {
    entries: BTreeMap<LogicalBlockId, DirectoryEntry>,
    pins: BTreeMap<(LogicalBlockId, ReplicaLocation), u32>,
}

impl ResidencyDirectory {
    /// Publishes a fully written and verified physical replica.
    pub fn register(&mut self, id: LogicalBlockId, location: ReplicaLocation) {
        self.entries
            .entry(id)
            .or_default()
            .replicas
            .insert(location);
    }

    /// Returns the current directory entry.
    #[must_use]
    pub fn get(&self, id: &LogicalBlockId) -> Option<&DirectoryEntry> {
        self.entries.get(id)
    }

    /// Pins one registered replica against reclamation while it is being read or transferred.
    pub fn pin(&mut self, id: LogicalBlockId, location: ReplicaLocation) -> bool {
        if !self
            .entries
            .get(&id)
            .is_some_and(|entry| entry.replicas.contains(&location))
        {
            return false;
        }
        let count = self.pins.entry((id, location)).or_default();
        let Some(next) = count.checked_add(1) else {
            return false;
        };
        *count = next;
        true
    }

    /// Releases one pin previously acquired for this exact replica generation.
    pub fn unpin(&mut self, id: &LogicalBlockId, location: &ReplicaLocation) -> bool {
        let key = (*id, location.clone());
        let Some(count) = self.pins.get_mut(&key) else {
            return false;
        };
        *count -= 1;
        if *count == 0 {
            self.pins.remove(&key);
        }
        true
    }

    /// Removes one exact generation only when unpinned and another verified copy remains.
    pub fn remove_generation(&mut self, id: &LogicalBlockId, location: &ReplicaLocation) -> bool {
        if self.pins.contains_key(&(*id, location.clone())) {
            return false;
        }
        let Some(entry) = self.entries.get_mut(id) else {
            return false;
        };
        if entry.replicas.len() <= 1 {
            return false;
        }
        entry.replicas.remove(location)
    }

    /// Evicts one exact physical replica after the caller has decided to discard it.
    ///
    /// Unlike `remove_generation`, this operation may remove the final copy and
    /// delete the logical directory entry. It rejects pinned replicas. Callers must use it
    /// only after an explicit cache-eviction decision, never as a transfer primitive.
    pub fn evict_unpinned_replica(
        &mut self,
        id: &LogicalBlockId,
        location: &ReplicaLocation,
    ) -> bool {
        if self.pins.contains_key(&(*id, location.clone())) {
            return false;
        }
        let Some(entry) = self.entries.get_mut(id) else {
            return false;
        };
        if !entry.replicas.remove(location) {
            return false;
        }
        if entry.replicas.is_empty() {
            self.entries.remove(id);
        }
        true
    }

    /// Removes a redundant HBM replica before any host or last-copy replica.
    ///
    /// The caller must ensure that the candidate is inactive and unpinned.
    pub fn reclaim_duplicate_hbm(&mut self, id: &LogicalBlockId) -> Option<ReplicaLocation> {
        let entry = self.entries.get_mut(id)?;
        let hbm_replicas = entry
            .replicas
            .iter()
            .filter(|location| matches!(location, ReplicaLocation::InstanceHbm { .. }))
            .count();
        if hbm_replicas < 2 {
            return None;
        }
        let candidate = entry
            .replicas
            .iter()
            .find(|location| {
                matches!(location, ReplicaLocation::InstanceHbm { .. })
                    && !self.pins.contains_key(&(*id, (*location).clone()))
            })
            .cloned()?;
        entry.replicas.remove(&candidate);
        Some(candidate)
    }

    /// Number of logical blocks currently reachable from at least one registered location.
    #[must_use]
    pub fn logical_blocks(&self) -> usize {
        self.entries.len()
    }
}

/// Transfer phase for a source-preserving promotion or demotion.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransferPhase {
    /// Transfer has reserved its destination and is in progress.
    InFlight,
    /// Destination has been verified and committed.
    Committed,
    /// Transfer failed; source remains authoritative.
    Aborted,
}

/// Two-phase transfer record. Source remains authoritative until destination commit.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TransferTxn {
    source: ReplicaLocation,
    destination: ReplicaLocation,
    generation: u64,
    phase: TransferPhase,
}

impl TransferTxn {
    /// Starts a transfer while the caller pins the source and reserves destination capacity.
    #[must_use]
    pub fn begin(source: ReplicaLocation, destination: ReplicaLocation, generation: u64) -> Self {
        Self {
            source,
            destination,
            generation,
            phase: TransferPhase::InFlight,
        }
    }

    /// Publishes a verified destination replica before marking the transfer committed.
    /// The source remains registered until separately reclaimed after safety checks.
    pub fn commit_to_directory(
        &mut self,
        observed_generation: u64,
        id: LogicalBlockId,
        directory: &mut ResidencyDirectory,
    ) -> bool {
        let destination_generation = match self.destination {
            ReplicaLocation::InstanceHbm { generation, .. }
            | ReplicaLocation::Host { generation, .. } => generation,
            ReplicaLocation::TensorFoldVulkan {
                arena_generation, ..
            } => arena_generation,
        };
        let source_is_pinned = directory
            .entries
            .get(&id)
            .is_some_and(|entry| entry.replicas.contains(&self.source))
            && directory.pins.contains_key(&(id, self.source.clone()));
        if self.phase != TransferPhase::InFlight
            || observed_generation != self.generation
            || destination_generation != self.generation
            || !source_is_pinned
        {
            return false;
        }
        directory.register(id, self.destination.clone());
        self.phase = TransferPhase::Committed;
        true
    }

    /// Commits only after destination bytes and compatibility metadata are verified.
    pub fn commit(&mut self, observed_generation: u64) -> bool {
        if self.phase != TransferPhase::InFlight || observed_generation != self.generation {
            return false;
        }
        self.phase = TransferPhase::Committed;
        true
    }

    /// Aborts a failed transfer without invalidating the source.
    pub fn abort(&mut self) -> bool {
        if self.phase != TransferPhase::InFlight {
            return false;
        }
        self.phase = TransferPhase::Aborted;
        true
    }

    /// Returns the source location.
    #[must_use]
    pub fn source(&self) -> &ReplicaLocation {
        &self.source
    }

    /// Returns the destination location.
    #[must_use]
    pub fn destination(&self) -> &ReplicaLocation {
        &self.destination
    }

    /// Returns the fencing generation.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns the transfer phase.
    #[must_use]
    pub const fn phase(&self) -> TransferPhase {
        self.phase
    }
}

/// Computes the number of contiguous leading request blocks present in a lookup result.
#[must_use]
pub fn reachable_frontier(
    request: &[LogicalBlockId],
    reachable: &BTreeSet<LogicalBlockId>,
) -> usize {
    request
        .iter()
        .take_while(|block| reachable.contains(block))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u8) -> LogicalBlockId {
        LogicalBlockId {
            namespace: NamespaceDigest(Digest([1; 32])),
            prefix_digest: Digest([n; 32]),
        }
    }

    #[test]
    fn explicit_eviction_can_remove_last_copy_but_never_a_pinned_copy() {
        let mut directory = ResidencyDirectory::default();
        let key = id(7);
        let location = ReplicaLocation::InstanceHbm {
            instance: 0,
            allocation: 7,
            generation: 1,
        };
        directory.register(key, location.clone());

        assert!(directory.pin(key, location.clone()));
        assert!(!directory.evict_unpinned_replica(&key, &location));
        assert!(directory.unpin(&key, &location));
        assert!(directory.evict_unpinned_replica(&key, &location));
        assert!(directory.get(&key).is_none());
        assert_eq!(directory.logical_blocks(), 0);
    }

    #[test]
    fn explicit_eviction_removes_only_the_selected_physical_replica() {
        let mut directory = ResidencyDirectory::default();
        let key = id(8);
        let local = ReplicaLocation::InstanceHbm {
            instance: 0,
            allocation: 8,
            generation: 1,
        };
        let host = ReplicaLocation::Host {
            object: 8,
            generation: 1,
        };
        directory.register(key, local.clone());
        directory.register(key, host.clone());

        assert!(directory.evict_unpinned_replica(&key, &local));
        let remaining = directory.get(&key).expect("host copy remains");
        assert_eq!(
            remaining.replicas().cloned().collect::<Vec<_>>(),
            vec![host]
        );
    }

    #[test]
    fn directory_keeps_logical_identity_across_physical_replicas() {
        let mut directory = ResidencyDirectory::default();
        let key = id(1);
        let first = ReplicaLocation::InstanceHbm {
            instance: 0,
            allocation: 7,
            generation: 1,
        };
        let second = ReplicaLocation::InstanceHbm {
            instance: 1,
            allocation: 9,
            generation: 1,
        };
        directory.register(key, first.clone());
        directory.register(key, second.clone());
        assert_eq!(directory.logical_blocks(), 1);
        assert_eq!(directory.get(&key).unwrap().replicas().count(), 2);
        assert_eq!(directory.reclaim_duplicate_hbm(&key), Some(first));
        assert_eq!(directory.get(&key).unwrap().replicas().count(), 1);
        assert!(!directory.remove_generation(&key, &second));
        assert_eq!(directory.get(&key).unwrap().replicas().count(), 1);
    }

    #[test]
    fn stale_generation_cannot_commit_or_remove_new_replica() {
        let mut transfer = TransferTxn::begin(
            ReplicaLocation::Host {
                object: 3,
                generation: 4,
            },
            ReplicaLocation::InstanceHbm {
                instance: 0,
                allocation: 2,
                generation: 5,
            },
            5,
        );
        assert!(!transfer.commit(4));
        assert_eq!(transfer.phase(), TransferPhase::InFlight);
        assert!(transfer.commit(5));
        assert!(!transfer.abort());
    }

    #[test]
    fn failed_transfer_leaves_source_authoritative() {
        let source = ReplicaLocation::Host {
            object: 8,
            generation: 2,
        };
        let mut transfer = TransferTxn::begin(
            source.clone(),
            ReplicaLocation::InstanceHbm {
                instance: 1,
                allocation: 4,
                generation: 3,
            },
            3,
        );
        assert!(transfer.abort());
        assert_eq!(transfer.source(), &source);
        assert_eq!(transfer.phase(), TransferPhase::Aborted);
    }

    #[test]
    fn pinned_replica_cannot_be_reclaimed_until_unpinned() {
        let mut directory = ResidencyDirectory::default();
        let key = id(4);
        let source = ReplicaLocation::InstanceHbm {
            instance: 0,
            allocation: 1,
            generation: 1,
        };
        let host = ReplicaLocation::Host {
            object: 9,
            generation: 2,
        };
        directory.register(key, source.clone());
        directory.register(key, host);
        assert!(directory.pin(key, source.clone()));
        assert!(!directory.remove_generation(&key, &source));
        assert_eq!(directory.reclaim_duplicate_hbm(&key), None);
        assert!(directory.unpin(&key, &source));
        assert!(directory.remove_generation(&key, &source));
    }

    #[test]
    fn single_hbm_copy_is_not_reclaimed_just_because_host_copy_exists() {
        let mut directory = ResidencyDirectory::default();
        let key = id(6);
        directory.register(
            key,
            ReplicaLocation::InstanceHbm {
                instance: 0,
                allocation: 1,
                generation: 1,
            },
        );
        directory.register(
            key,
            ReplicaLocation::Host {
                object: 2,
                generation: 2,
            },
        );
        assert_eq!(directory.reclaim_duplicate_hbm(&key), None);
    }

    #[test]
    fn transfer_publishes_destination_before_source_release() {
        let key = id(5);
        let source = ReplicaLocation::Host {
            object: 1,
            generation: 2,
        };
        let destination = ReplicaLocation::InstanceHbm {
            instance: 0,
            allocation: 3,
            generation: 3,
        };
        let mut directory = ResidencyDirectory::default();
        directory.register(key, source.clone());
        let mut transfer = TransferTxn::begin(source.clone(), destination.clone(), 3);
        assert!(!transfer.commit_to_directory(2, key, &mut directory));
        assert!(!transfer.commit_to_directory(3, key, &mut directory));
        assert!(directory.pin(key, source.clone()));
        assert!(transfer.commit_to_directory(3, key, &mut directory));
        assert!(
            directory
                .get(&key)
                .unwrap()
                .replicas()
                .any(|item| item == &source)
        );
        assert!(
            directory
                .get(&key)
                .unwrap()
                .replicas()
                .any(|item| item == &destination)
        );
        assert!(!directory.remove_generation(&key, &source));
        assert!(directory.unpin(&key, &source));
        assert!(directory.remove_generation(&key, &source));
    }

    #[test]
    fn duplicate_reclamation_skips_pinned_replica_and_selects_next_copy() {
        let mut directory = ResidencyDirectory::default();
        let key = id(9);
        let first = ReplicaLocation::InstanceHbm {
            instance: 0,
            allocation: 9,
            generation: 1,
        };
        let second = ReplicaLocation::InstanceHbm {
            instance: 1,
            allocation: 9,
            generation: 1,
        };
        let third = ReplicaLocation::InstanceHbm {
            instance: 2,
            allocation: 9,
            generation: 1,
        };
        directory.register(key, first.clone());
        directory.register(key, second.clone());
        directory.register(key, third.clone());

        assert!(directory.pin(key, first.clone()));
        assert_eq!(directory.reclaim_duplicate_hbm(&key), Some(second.clone()));
        assert!(directory.get(&key).is_some_and(|entry| {
            entry.replicas().any(|location| location == &first)
                && entry.replicas().any(|location| location == &third)
        }));
        assert!(directory.unpin(&key, &first));
    }

    #[test]
    fn stale_replica_generation_cannot_evict_a_replacement() {
        let mut directory = ResidencyDirectory::default();
        let key = id(10);
        let stale = ReplicaLocation::InstanceHbm {
            instance: 0,
            allocation: 10,
            generation: 1,
        };
        let current = ReplicaLocation::InstanceHbm {
            instance: 0,
            allocation: 10,
            generation: 2,
        };
        directory.register(key, stale.clone());
        assert!(directory.evict_unpinned_replica(&key, &stale));
        directory.register(key, current.clone());

        assert!(!directory.evict_unpinned_replica(&key, &stale));
        assert_eq!(
            directory
                .get(&key)
                .map(|entry| entry.replicas().cloned().collect::<Vec<_>>()),
            Some(vec![current])
        );
    }

    #[test]
    fn registering_the_same_physical_generation_is_idempotent() {
        let mut directory = ResidencyDirectory::default();
        let key = id(11);
        let location = ReplicaLocation::Host {
            object: 11,
            generation: 4,
        };
        directory.register(key, location.clone());
        directory.register(key, location);
        assert_eq!(
            directory.get(&key).map(|entry| entry.replicas().count()),
            Some(1)
        );
    }

    #[test]
    fn prefix_frontier_stops_at_first_hole() {
        let request = [id(1), id(2), id(3)];
        let reachable = [id(1), id(3)].into_iter().collect();
        assert_eq!(reachable_frontier(&request, &reachable), 1);
    }

    #[test]
    fn aborted_transfer_never_publishes_destination_and_keeps_source_authoritative() {
        let key = id(21);
        let source = ReplicaLocation::Host {
            object: 21,
            generation: 3,
        };
        let destination = ReplicaLocation::InstanceHbm {
            instance: 2,
            allocation: 21,
            generation: 4,
        };
        let mut directory = ResidencyDirectory::default();
        directory.register(key, source.clone());
        assert!(directory.pin(key, source.clone()));

        let mut transfer = TransferTxn::begin(source.clone(), destination.clone(), 4);
        assert!(transfer.abort());

        assert_eq!(transfer.phase(), TransferPhase::Aborted);
        let entry = directory.get(&key).expect("source remains registered");
        assert_eq!(
            entry.replicas().cloned().collect::<Vec<_>>(),
            vec![source.clone()]
        );
        assert!(!entry.replicas().any(|replica| replica == &destination));
        assert!(!directory.evict_unpinned_replica(&key, &source));
        assert!(directory.unpin(&key, &source));
        assert!(directory.evict_unpinned_replica(&key, &source));
    }

    #[test]
    fn stale_transfer_commit_does_not_publish_destination_or_release_source_pin() {
        let key = id(22);
        let source = ReplicaLocation::Host {
            object: 22,
            generation: 5,
        };
        let destination = ReplicaLocation::InstanceHbm {
            instance: 1,
            allocation: 22,
            generation: 6,
        };
        let mut directory = ResidencyDirectory::default();
        directory.register(key, source.clone());
        assert!(directory.pin(key, source.clone()));

        let mut transfer = TransferTxn::begin(source.clone(), destination.clone(), 6);
        assert!(!transfer.commit_to_directory(5, key, &mut directory));

        assert_eq!(transfer.phase(), TransferPhase::InFlight);
        let entry = directory.get(&key).expect("source remains registered");
        assert_eq!(
            entry.replicas().cloned().collect::<Vec<_>>(),
            vec![source.clone()]
        );
        assert!(!entry.replicas().any(|replica| replica == &destination));
        assert!(!directory.evict_unpinned_replica(&key, &source));
    }
}
