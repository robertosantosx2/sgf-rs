//! Read-only projection of a TensorFold-style paged-KV observer stream.
//!
//! This module is deliberately engine-neutral and host-only. It models identities and
//! reconciliation semantics; it is not a live TensorFold adapter and never controls
//! allocator state.

use std::collections::{BTreeMap, BTreeSet};

use crate::{LogicalBlockId, ReplicaLocation};

/// Identity of one pool construction. Recreating a pool requires a new generation.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct PoolIdentity {
    /// Identity of the TensorFold runtime instance that owns the pool.
    pub runtime_instance: u64,
    /// Pool identifier within the runtime instance.
    pub pool_id: u64,
    /// Monotonic generation distinguishing pool recreations.
    pub pool_generation: u64,
}

/// One lifetime of a physical slot. Slot index alone is intentionally insufficient.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct SlotLifetime {
    /// Pool construction that owns this slot.
    pub pool: PoolIdentity,
    /// Physical slot index within the pool.
    pub slot_index: u32,
    /// Generation distinguishing reuse of the same slot index.
    pub slot_generation: u64,
}

/// Stable logical page coordinate, independent of its current physical backing.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct LogicalPage {
    /// Pool construction that owns the virtual address space.
    pub pool: PoolIdentity,
    /// Virtual buffer identifier supplied by the pool owner.
    pub virtual_buffer: u64,
    /// Page index within the virtual buffer.
    pub virtual_page: u64,
}

/// Reuse semantics reported by the pool owner.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReuseKind {
    /// Slot capacity can be reused inside the still-owned pool backing.
    PoolCapacityReusable,
    /// Backing storage was actually released to the upstream allocator.
    BackingReleased,
}

/// Committed observer facts. No event represents a request to mutate TensorFold.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PoolEvent {
    /// A physical slot lifetime became allocated and available to the pool.
    SlotAcquired {
        /// Newly allocated slot lifetime.
        slot: SlotLifetime,
    },
    /// A logical page was mapped to an allocated physical slot.
    PageMapped {
        /// Logical page whose active mapping changed.
        page: LogicalPage,
        /// Physical slot now backing the page.
        slot: SlotLifetime,
    },
    /// An active logical page mapping was removed.
    PageUnmapped {
        /// Logical page whose mapping was removed.
        page: LogicalPage,
        /// Physical slot previously backing the page.
        prior: SlotLifetime,
    },
    /// A page was remapped to a new slot while preserving the old version.
    CopyOnWrite {
        /// Logical page receiving the new active mapping.
        page: LogicalPage,
        /// Previously active physical slot.
        old: SlotLifetime,
        /// New physical slot backing the active page.
        new: SlotLifetime,
    },
    /// A named snapshot retained an immutable set of page mappings.
    SnapshotRetained {
        /// Non-zero snapshot identifier unique within the pool generation.
        snapshot_id: u64,
        /// Logical-page to physical-slot mappings retained by the snapshot.
        mappings: Vec<(LogicalPage, SlotLifetime)>,
    },
    /// The active mapping was replaced with the retained snapshot's mappings.
    SnapshotRestored {
        /// Identifier of the snapshot restored as the active mapping.
        snapshot_id: u64,
    },
    /// A retained snapshot and its references were released.
    SnapshotReleased {
        /// Identifier of the released snapshot.
        snapshot_id: u64,
    },
    /// A slot became eligible for reuse according to the pool owner's contract.
    SlotReusable {
        /// Physical slot lifetime whose reuse state changed.
        slot: SlotLifetime,
        /// Whether capacity is reusable in-pool or backing storage was released.
        kind: ReuseKind,
    },
    /// The pool generation was destroyed and all its handles became invalid.
    PoolDestroyed,
}

/// One event in a single pool's sequence domain.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PoolEventEnvelope {
    /// Pool generation that emitted the event.
    pub pool: PoolIdentity,
    /// Strictly increasing event sequence within this pool generation.
    pub sequence: u64,
    /// Committed observer fact.
    pub event: PoolEvent,
}

/// Complete authoritative state captured at one pool-owned observation point.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PoolSnapshot {
    pub pool: PoolIdentity,
    /// Last event sequence reflected by this snapshot.
    pub through_sequence: u64,
    /// All currently allocated slot lifetimes, including unmapped/pending-safe slots.
    pub active_slots: Vec<SlotLifetime>,
    /// Current active logical-page mappings.
    pub mappings: Vec<(LogicalPage, SlotLifetime)>,
    /// Retained snapshot IDs and their immutable logical-page mappings.
    pub retained_snapshots: Vec<(u64, Vec<(LogicalPage, SlotLifetime)>)>,
    /// Slots declared reusable by the pool owner and their reuse semantics.
    pub reusable_slots: Vec<(SlotLifetime, ReuseKind)>,
    /// Persistent per-index generation high-watermarks, including absent slots.
    /// The engine must retain these until this pool generation is destroyed.
    pub slot_generation_watermarks: Vec<(u32, u64)>,
    /// Whether the snapshot contains the complete authoritative pool state.
    pub complete: bool,
    /// Whether synchronization with the pool owner may have been lost or raced.
    pub synchronization_uncertain: bool,
}

/// Current read-only projection of one pool generation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PoolProjection {
    pool: PoolIdentity,
    last_sequence: u64,
    complete: bool,
    destroyed: bool,
    acquired: BTreeSet<SlotLifetime>,
    highest_slot_generation: BTreeMap<u32, u64>,
    mappings: BTreeMap<LogicalPage, SlotLifetime>,
    snapshots: BTreeMap<u64, BTreeMap<LogicalPage, SlotLifetime>>,
    reusable: BTreeMap<SlotLifetime, ReuseKind>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Result of applying one pool event to the local projection.
pub enum ProjectionOutcome {
    /// Event was the next sequence and its state transition was applied.
    Applied,
    /// Event sequence was already accepted; local state was unchanged.
    Duplicate,
    /// A complete authoritative snapshot is required before further events can apply.
    NeedsSnapshot,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Validation or state-transition failures returned by the pool projection.
pub enum ProjectionError {
    /// Pool, slot, or sequence identity contains a forbidden zero or mismatch.
    InvalidIdentity,
    /// Event or page belongs to a different pool generation.
    WrongPool,
    /// Snapshot is incomplete, uncertain, duplicated, or inconsistent.
    InvalidSnapshot,
    /// Event references a slot lifetime not known to the projection.
    UnknownSlot,
    /// Event conflicts with the current page or slot mapping.
    MappingConflict,
    /// Event attempts to remove a mapping that is not currently active.
    UnknownMapping,
    /// Event references a snapshot identifier that is not retained.
    UnknownSnapshot,
    /// Slot remains referenced by an active mapping or retained snapshot.
    SlotStillReferenced,
    /// Slot has been declared reusable and cannot accept a new mapping.
    SlotUnavailable,
    /// Projection is incomplete or destroyed and cannot resolve replicas.
    IncompleteProjection,
    /// Supplied SGF arena generation is zero.
    InvalidArenaGeneration,
    /// No canonical SGF block identity was supplied for a page version.
    UnresolvedLogicalPage,
    /// One physical slot was associated with conflicting logical block identities.
    PhysicalIdentityConflict,
    /// Pool generation was destroyed and cannot accept further events.
    Destroyed,
}

impl PoolProjection {
    /// Creates an empty projection for one non-zero pool identity.
    ///
    /// # Errors
    ///
    /// Returns [`ProjectionError::InvalidIdentity`] when any pool identity component is zero.
    pub fn new(pool: PoolIdentity) -> Result<Self, ProjectionError> {
        if pool.runtime_instance == 0 || pool.pool_id == 0 || pool.pool_generation == 0 {
            return Err(ProjectionError::InvalidIdentity);
        }
        Ok(Self {
            pool,
            last_sequence: 0,
            complete: true,
            destroyed: false,
            acquired: BTreeSet::new(),
            highest_slot_generation: BTreeMap::new(),
            mappings: BTreeMap::new(),
            snapshots: BTreeMap::new(),
            reusable: BTreeMap::new(),
        })
    }

    /// Returns the pool generation represented by this projection.
    pub const fn pool(&self) -> PoolIdentity {
        self.pool
    }
    /// Returns the last event sequence accepted by this projection.
    pub const fn last_sequence(&self) -> u64 {
        self.last_sequence
    }
    /// Returns whether the projection is synchronized with a complete event history or snapshot.
    pub const fn is_complete(&self) -> bool {
        self.complete
    }
    /// Returns whether the pool generation has been destroyed.
    pub const fn is_destroyed(&self) -> bool {
        self.destroyed
    }

    /// Returns the active logical-page to physical-slot mappings.
    pub fn mappings(&self) -> &BTreeMap<LogicalPage, SlotLifetime> {
        &self.mappings
    }
    /// Returns retained snapshot mappings keyed by snapshot identifier.
    pub fn snapshots(&self) -> &BTreeMap<u64, BTreeMap<LogicalPage, SlotLifetime>> {
        &self.snapshots
    }
    /// Returns slot lifetimes declared reusable by the pool owner.
    pub fn reusable(&self) -> &BTreeMap<SlotLifetime, ReuseKind> {
        &self.reusable
    }

    /// Apply exactly the next committed event. Gaps fail closed until snapshot repair.
    ///
    /// # Errors
    ///
    /// Returns [`ProjectionError`] when the event belongs to another pool, violates an
    /// identity or state invariant, or references unknown/unavailable state.
    pub fn apply(
        &mut self,
        envelope: &PoolEventEnvelope,
    ) -> Result<ProjectionOutcome, ProjectionError> {
        if envelope.pool != self.pool {
            return Err(ProjectionError::WrongPool);
        }
        if envelope.sequence == 0 {
            return Err(ProjectionError::InvalidIdentity);
        }
        if envelope.sequence <= self.last_sequence {
            return Ok(ProjectionOutcome::Duplicate);
        }
        if !self.complete || self.destroyed {
            return Err(ProjectionError::Destroyed);
        }
        if envelope.sequence != self.last_sequence.saturating_add(1) {
            self.complete = false;
            return Ok(ProjectionOutcome::NeedsSnapshot);
        }

        match &envelope.event {
            PoolEvent::SlotAcquired { slot } => {
                if slot.pool != self.pool || slot.slot_generation == 0 {
                    return Err(ProjectionError::InvalidIdentity);
                }
                // A reused index must advance only after its previous lifetime was
                // explicitly declared safe to reuse. Retire that old identity so stale
                // mappings/events cannot keep referring to a recycled physical slot.
                if let Some(previous_generation) =
                    self.highest_slot_generation.get(&slot.slot_index).copied()
                {
                    if slot.slot_generation <= previous_generation {
                        return Err(ProjectionError::MappingConflict);
                    }
                    let previous = SlotLifetime {
                        pool: self.pool,
                        slot_index: slot.slot_index,
                        slot_generation: previous_generation,
                    };
                    if !self.reusable.contains_key(&previous) {
                        return Err(ProjectionError::SlotStillReferenced);
                    }
                    self.acquired.remove(&previous);
                    self.reusable.remove(&previous);
                }
                self.highest_slot_generation
                    .insert(slot.slot_index, slot.slot_generation);
                self.acquired.insert(*slot);
            }
            PoolEvent::PageMapped { page, slot } => {
                if page.pool != self.pool || slot.pool != self.pool || !self.acquired.contains(slot)
                {
                    return Err(ProjectionError::UnknownSlot);
                }
                if self.reusable.contains_key(slot) {
                    return Err(ProjectionError::SlotUnavailable);
                }
                if self
                    .mappings
                    .get(page)
                    .is_some_and(|current| current != slot)
                {
                    return Err(ProjectionError::MappingConflict);
                }
                self.mappings.insert(*page, *slot);
            }
            PoolEvent::PageUnmapped { page, prior } => {
                if page.pool != self.pool
                    || (prior.pool != self.pool || !self.acquired.contains(prior))
                {
                    return Err(ProjectionError::UnknownSlot);
                }
                if self.mappings.get(page) != Some(prior) {
                    return Err(ProjectionError::UnknownMapping);
                }
                self.mappings.remove(page);
            }
            PoolEvent::CopyOnWrite { page, old, new } => {
                if page.pool != self.pool
                    || old.pool != self.pool
                    || !self.acquired.contains(old)
                    || new.pool != self.pool
                    || !self.acquired.contains(new)
                {
                    return Err(ProjectionError::UnknownSlot);
                }
                if self.reusable.contains_key(new) {
                    return Err(ProjectionError::SlotUnavailable);
                }
                if old == new || self.mappings.get(page) != Some(old) {
                    return Err(ProjectionError::MappingConflict);
                }
                self.mappings.insert(*page, *new);
            }
            PoolEvent::SnapshotRetained {
                snapshot_id,
                mappings,
            } => {
                if *snapshot_id == 0 || self.snapshots.contains_key(snapshot_id) {
                    return Err(ProjectionError::MappingConflict);
                }
                let mut retained = BTreeMap::new();
                for (page, slot) in mappings {
                    if page.pool != self.pool {
                        return Err(ProjectionError::WrongPool);
                    }
                    if slot.pool != self.pool || !self.acquired.contains(slot) {
                        return Err(ProjectionError::UnknownSlot);
                    }
                    if self.reusable.contains_key(slot) {
                        return Err(ProjectionError::SlotUnavailable);
                    }
                    if retained.insert(*page, *slot).is_some() {
                        return Err(ProjectionError::MappingConflict);
                    }
                }
                self.snapshots.insert(*snapshot_id, retained);
            }
            PoolEvent::SnapshotRestored { snapshot_id } => {
                let restored = self
                    .snapshots
                    .get(snapshot_id)
                    .ok_or(ProjectionError::UnknownSnapshot)?
                    .clone();
                self.mappings = restored;
            }
            PoolEvent::SnapshotReleased { snapshot_id } => {
                if self.snapshots.remove(snapshot_id).is_none() {
                    return Err(ProjectionError::UnknownSnapshot);
                }
            }
            PoolEvent::SlotReusable { slot, kind } => {
                if slot.pool != self.pool || !self.acquired.contains(slot) {
                    return Err(ProjectionError::UnknownSlot);
                }
                if self.mappings.values().any(|mapped| mapped == slot)
                    || self
                        .snapshots
                        .values()
                        .any(|held| held.values().any(|mapped| mapped == slot))
                {
                    return Err(ProjectionError::SlotStillReferenced);
                }
                self.reusable.insert(*slot, *kind);
            }
            PoolEvent::PoolDestroyed => {
                self.destroyed = true;
                self.complete = false;
                self.mappings.clear();
                self.snapshots.clear();
                self.reusable.clear();
            }
        }
        self.last_sequence = envelope.sequence;
        Ok(ProjectionOutcome::Applied)
    }

    /// Replace local state from a complete, internally consistent authoritative snapshot.
    ///
    /// # Errors
    ///
    /// Returns [`ProjectionError`] when the snapshot is uncertain, incomplete, inconsistent,
    /// belongs to another pool, or would roll back a slot generation.
    pub fn reconcile(&mut self, snapshot: &PoolSnapshot) -> Result<(), ProjectionError> {
        if snapshot.pool != self.pool {
            return Err(ProjectionError::WrongPool);
        }
        if !snapshot.complete
            || snapshot.synchronization_uncertain
            || self.destroyed
            || snapshot.through_sequence < self.last_sequence
        {
            return Err(ProjectionError::InvalidSnapshot);
        }
        let mut acquired: BTreeSet<SlotLifetime> = BTreeSet::new();
        let mut highest_slot_generation: BTreeMap<u32, u64> = BTreeMap::new();
        for (slot_index, generation) in &snapshot.slot_generation_watermarks {
            if *generation == 0
                || highest_slot_generation
                    .insert(*slot_index, *generation)
                    .is_some()
            {
                return Err(ProjectionError::InvalidSnapshot);
            }
        }
        let mut mappings: BTreeMap<LogicalPage, SlotLifetime> = BTreeMap::new();
        let mut snapshots: BTreeMap<u64, BTreeMap<LogicalPage, SlotLifetime>> = BTreeMap::new();
        let mut reusable: BTreeMap<SlotLifetime, ReuseKind> = BTreeMap::new();

        // A physical slot index can have only one live lifetime in an authoritative
        // snapshot. A retained snapshot keeps that same lifetime alive; it cannot
        // coexist with a later generation of the same physical slot.
        let mut add_slot = |slot: SlotLifetime| -> Result<(), ProjectionError> {
            if slot.pool != self.pool || slot.slot_generation == 0 {
                return Err(ProjectionError::InvalidSnapshot);
            }
            if highest_slot_generation.get(&slot.slot_index) != Some(&slot.slot_generation) {
                return Err(ProjectionError::InvalidSnapshot);
            }
            acquired.insert(slot);
            Ok(())
        };

        let mut active_seen = BTreeSet::new();
        for slot in &snapshot.active_slots {
            if !active_seen.insert(*slot) {
                return Err(ProjectionError::InvalidSnapshot);
            }
            add_slot(*slot)?;
        }
        for (page, slot) in &snapshot.mappings {
            if page.pool != self.pool {
                return Err(ProjectionError::InvalidSnapshot);
            }
            add_slot(*slot)?;
            if mappings.insert(*page, *slot).is_some() {
                return Err(ProjectionError::MappingConflict);
            }
        }
        for (id, retained_mappings) in &snapshot.retained_snapshots {
            if *id == 0 || snapshots.contains_key(id) {
                return Err(ProjectionError::InvalidSnapshot);
            }
            let mut retained = BTreeMap::new();
            for (page, slot) in retained_mappings {
                if page.pool != self.pool {
                    return Err(ProjectionError::InvalidSnapshot);
                }
                add_slot(*slot)?;
                if retained.insert(*page, *slot).is_some() {
                    return Err(ProjectionError::InvalidSnapshot);
                }
            }
            snapshots.insert(*id, retained);
        }
        let mut reusable_seen = BTreeSet::new();
        for (slot, kind) in &snapshot.reusable_slots {
            if !reusable_seen.insert(*slot)
                || mappings.values().any(|mapped| mapped == slot)
                || snapshots
                    .values()
                    .any(|held| held.values().any(|mapped| mapped == slot))
            {
                return Err(ProjectionError::InvalidSnapshot);
            }
            add_slot(*slot)?;
            reusable.insert(*slot, *kind);
        }

        // An authoritative snapshot may repair missing events, but it must not
        // roll a physical slot's lifetime counter backwards within this pool
        // generation. Otherwise a delayed/stale snapshot could resurrect an ABA
        // identity even when its sequence watermark is newer.
        for (slot_index, observed_generation) in &self.highest_slot_generation {
            if highest_slot_generation
                .get(slot_index)
                .is_none_or(|snapshot_generation| snapshot_generation < observed_generation)
            {
                return Err(ProjectionError::InvalidSnapshot);
            }
        }

        self.acquired = acquired;
        self.highest_slot_generation = highest_slot_generation;
        self.mappings = mappings;
        self.snapshots = snapshots;
        self.reusable = reusable;
        self.last_sequence = snapshot.through_sequence;
        self.complete = true;
        Ok(())
    }
}

/// Identifies which immutable content version a logical page represents.
///
/// A page in the active page table may have diverged from the same page retained by a
/// snapshot after copy-on-write. The snapshot ID is therefore part of the resolver key.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct PageVersion {
    /// None denotes the current active mapping; Some(id) denotes a retained snapshot.
    pub snapshot_id: Option<u64>,
    /// Logical page whose active or retained-snapshot version is identified.
    pub page: LogicalPage,
}

/// Build a lossless, read-only view of TensorFold physical replicas for CoRE.
///
/// The caller supplies canonical SGF block identities separately for each active or
/// snapshot page version. This is intentional: a TensorFold virtual page address is not
/// itself a content digest, and COW can make the active and snapshot versions differ.
///
/// The returned set contains one entry per distinct logical-block/physical-replica pair.
/// Multiple replicas of one block are preserved. No directory or engine state is mutated.
///
/// # Errors
///
/// Returns [`ProjectionError`] when the projection is incomplete, an identity is invalid,
/// a page version cannot be resolved, or physical identity conflicts are detected.
pub fn project_core_replicas(
    projection: &PoolProjection,
    arena_generation: u64,
    logical_blocks: &BTreeMap<PageVersion, LogicalBlockId>,
) -> Result<BTreeSet<(LogicalBlockId, ReplicaLocation)>, ProjectionError> {
    if !projection.is_complete() || projection.is_destroyed() {
        return Err(ProjectionError::IncompleteProjection);
    }
    if arena_generation == 0 {
        return Err(ProjectionError::InvalidArenaGeneration);
    }

    fn insert_replica(
        projection: &PoolProjection,
        arena_generation: u64,
        logical_blocks: &BTreeMap<PageVersion, LogicalBlockId>,
        version: PageVersion,
        slot: SlotLifetime,
        replicas: &mut BTreeSet<(LogicalBlockId, ReplicaLocation)>,
        physical_owners: &mut BTreeMap<ReplicaLocation, LogicalBlockId>,
    ) -> Result<(), ProjectionError> {
        if version.page.pool != projection.pool() || slot.pool != projection.pool() {
            return Err(ProjectionError::WrongPool);
        }
        if !projection.acquired.contains(&slot) {
            return Err(ProjectionError::UnknownSlot);
        }
        if projection.reusable.contains_key(&slot) {
            return Err(ProjectionError::SlotUnavailable);
        }
        let block = *logical_blocks
            .get(&version)
            .ok_or(ProjectionError::UnresolvedLogicalPage)?;
        let location = ReplicaLocation::TensorFoldVulkan {
            runtime_instance: slot.pool.runtime_instance,
            arena_generation,
            pool_id: slot.pool.pool_id,
            pool_generation: slot.pool.pool_generation,
            slot_index: slot.slot_index,
            slot_generation: slot.slot_generation,
        };
        if physical_owners
            .get(&location)
            .is_some_and(|owner| *owner != block)
        {
            return Err(ProjectionError::PhysicalIdentityConflict);
        }
        physical_owners.insert(location.clone(), block);
        replicas.insert((block, location));
        Ok(())
    }

    let mut replicas = BTreeSet::new();
    let mut physical_owners = BTreeMap::new();

    for (page, slot) in &projection.mappings {
        insert_replica(
            projection,
            arena_generation,
            logical_blocks,
            PageVersion {
                snapshot_id: None,
                page: *page,
            },
            *slot,
            &mut replicas,
            &mut physical_owners,
        )?;
    }
    for (snapshot_id, mappings) in &projection.snapshots {
        for (page, slot) in mappings {
            insert_replica(
                projection,
                arena_generation,
                logical_blocks,
                PageVersion {
                    snapshot_id: Some(*snapshot_id),
                    page: *page,
                },
                *slot,
                &mut replicas,
                &mut physical_owners,
            )?;
        }
    }

    Ok(replicas)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Digest, NamespaceDigest};

    fn logical_block(n: u8) -> LogicalBlockId {
        LogicalBlockId {
            namespace: NamespaceDigest(Digest([1; 32])),
            prefix_digest: Digest([n; 32]),
        }
    }

    fn pool() -> PoolIdentity {
        PoolIdentity {
            runtime_instance: 1,
            pool_id: 7,
            pool_generation: 3,
        }
    }
    fn slot(index: u32, generation: u64) -> SlotLifetime {
        SlotLifetime {
            pool: pool(),
            slot_index: index,
            slot_generation: generation,
        }
    }
    fn page(index: u64) -> LogicalPage {
        LogicalPage {
            pool: pool(),
            virtual_buffer: 2,
            virtual_page: index,
        }
    }
    fn event(sequence: u64, event: PoolEvent) -> PoolEventEnvelope {
        PoolEventEnvelope {
            pool: pool(),
            sequence,
            event,
        }
    }

    #[test]
    fn slot_reuse_is_a_new_lifetime_and_never_aba_aliases() {
        let mut p = PoolProjection::new(pool()).unwrap();
        p.apply(&event(1, PoolEvent::SlotAcquired { slot: slot(4, 1) }))
            .unwrap();
        p.apply(&event(
            2,
            PoolEvent::SlotReusable {
                slot: slot(4, 1),
                kind: ReuseKind::PoolCapacityReusable,
            },
        ))
        .unwrap();
        p.apply(&event(3, PoolEvent::SlotAcquired { slot: slot(4, 2) }))
            .unwrap();
        assert!(!p.reusable().contains_key(&slot(4, 1)));
        assert!(!p.reusable().contains_key(&slot(4, 2)));
        assert_ne!(slot(4, 1), slot(4, 2));
    }

    #[test]
    fn slot_generation_cannot_move_backwards_after_reuse() {
        let mut p = PoolProjection::new(pool()).unwrap();
        p.apply(&event(1, PoolEvent::SlotAcquired { slot: slot(4, 2) }))
            .unwrap();
        assert_eq!(
            p.apply(&event(2, PoolEvent::SlotAcquired { slot: slot(4, 1) })),
            Err(ProjectionError::MappingConflict)
        );
    }

    #[test]
    fn reacquisition_retires_the_previous_slot_lifetime() {
        let mut p = PoolProjection::new(pool()).unwrap();
        p.apply(&event(1, PoolEvent::SlotAcquired { slot: slot(4, 1) }))
            .unwrap();
        p.apply(&event(
            2,
            PoolEvent::SlotReusable {
                slot: slot(4, 1),
                kind: ReuseKind::PoolCapacityReusable,
            },
        ))
        .unwrap();
        p.apply(&event(3, PoolEvent::SlotAcquired { slot: slot(4, 2) }))
            .unwrap();

        assert!(!p.reusable().contains_key(&slot(4, 1)));
        assert_eq!(
            p.apply(&event(
                4,
                PoolEvent::PageMapped {
                    page: page(0),
                    slot: slot(4, 1)
                }
            )),
            Err(ProjectionError::UnknownSlot)
        );
        assert_eq!(
            p.apply(&event(
                4,
                PoolEvent::PageMapped {
                    page: page(0),
                    slot: slot(4, 2)
                }
            )),
            Ok(ProjectionOutcome::Applied)
        );
    }

    #[test]
    fn slot_cannot_be_reacquired_before_safe_reuse_event() {
        let mut p = PoolProjection::new(pool()).unwrap();
        p.apply(&event(1, PoolEvent::SlotAcquired { slot: slot(4, 1) }))
            .unwrap();
        assert_eq!(
            p.apply(&event(2, PoolEvent::SlotAcquired { slot: slot(4, 2) })),
            Err(ProjectionError::SlotStillReferenced)
        );
    }

    #[test]
    fn duplicate_delivery_is_ignored_but_sequence_gap_requires_snapshot() {
        let mut p = PoolProjection::new(pool()).unwrap();
        let e = event(1, PoolEvent::SlotAcquired { slot: slot(1, 1) });
        assert_eq!(p.apply(&e), Ok(ProjectionOutcome::Applied));
        assert_eq!(p.apply(&e), Ok(ProjectionOutcome::Duplicate));
        assert_eq!(
            p.apply(&event(3, PoolEvent::SlotAcquired { slot: slot(2, 1) })),
            Ok(ProjectionOutcome::NeedsSnapshot)
        );
        assert!(!p.is_complete());
    }

    #[test]
    fn snapshot_repair_restores_watermark_and_allows_only_following_events() {
        let mut p = PoolProjection::new(pool()).unwrap();
        p.apply(&event(1, PoolEvent::SlotAcquired { slot: slot(1, 1) }))
            .unwrap();
        assert_eq!(
            p.apply(&event(3, PoolEvent::SlotAcquired { slot: slot(2, 1) })),
            Ok(ProjectionOutcome::NeedsSnapshot)
        );
        p.reconcile(&PoolSnapshot {
            pool: pool(),
            through_sequence: 5,
            active_slots: vec![slot(2, 1)],
            mappings: vec![(page(0), slot(2, 1))],
            retained_snapshots: vec![],
            reusable_slots: vec![],
            slot_generation_watermarks: vec![(1, 1), (2, 1)],
            complete: true,
            synchronization_uncertain: false,
        })
        .unwrap();
        assert_eq!(p.last_sequence(), 5);
        assert!(p.is_complete());
        assert_eq!(p.mappings().get(&page(0)), Some(&slot(2, 1)));
        assert_eq!(
            p.apply(&event(
                6,
                PoolEvent::PageUnmapped {
                    page: page(0),
                    prior: slot(2, 1)
                }
            )),
            Ok(ProjectionOutcome::Applied)
        );
    }

    #[test]
    fn stale_snapshot_watermark_cannot_roll_projection_back() {
        let mut p = PoolProjection::new(pool()).unwrap();
        p.apply(&event(1, PoolEvent::SlotAcquired { slot: slot(1, 1) }))
            .unwrap();
        assert_eq!(
            p.reconcile(&PoolSnapshot {
                pool: pool(),
                through_sequence: 0,
                active_slots: vec![],
                mappings: vec![],
                retained_snapshots: vec![],
                reusable_slots: vec![],
                slot_generation_watermarks: vec![],
                complete: true,
                synchronization_uncertain: false,
            }),
            Err(ProjectionError::InvalidSnapshot)
        );
    }

    #[test]
    fn snapshot_watermarks_preserve_generations_for_absent_slots() {
        let mut p = PoolProjection::new(pool()).unwrap();
        p.apply(&event(1, PoolEvent::SlotAcquired { slot: slot(4, 3) }))
            .unwrap();
        assert_eq!(
            p.apply(&event(3, PoolEvent::SlotAcquired { slot: slot(8, 1) })),
            Ok(ProjectionOutcome::NeedsSnapshot)
        );

        p.reconcile(&PoolSnapshot {
            pool: pool(),
            through_sequence: 4,
            active_slots: vec![slot(8, 1)],
            mappings: vec![],
            retained_snapshots: vec![],
            reusable_slots: vec![],
            slot_generation_watermarks: vec![(4, 3), (8, 1)],
            complete: true,
            synchronization_uncertain: false,
        })
        .unwrap();

        for watermarks in [vec![(4, 2), (8, 1)], vec![(8, 1)]] {
            assert_eq!(
                p.reconcile(&PoolSnapshot {
                    pool: pool(),
                    through_sequence: 5,
                    active_slots: vec![slot(8, 1)],
                    mappings: vec![],
                    retained_snapshots: vec![],
                    reusable_slots: vec![],
                    slot_generation_watermarks: watermarks,
                    complete: true,
                    synchronization_uncertain: false,
                }),
                Err(ProjectionError::InvalidSnapshot)
            );
        }
    }

    #[test]
    fn snapshot_requires_a_watermark_for_every_represented_slot() {
        let mut p = PoolProjection::new(pool()).unwrap();
        let snapshot = PoolSnapshot {
            pool: pool(),
            through_sequence: 1,
            active_slots: vec![slot(4, 2)],
            mappings: vec![],
            retained_snapshots: vec![],
            reusable_slots: vec![],
            slot_generation_watermarks: vec![],
            complete: true,
            synchronization_uncertain: false,
        };
        assert_eq!(
            p.reconcile(&snapshot),
            Err(ProjectionError::InvalidSnapshot)
        );
        assert_eq!(p.last_sequence(), 0);
    }

    #[test]
    fn snapshot_rejects_duplicate_or_zero_slot_generation_watermarks() {
        for watermarks in [vec![(4, 0)], vec![(4, 2), (4, 3)]] {
            let mut p = PoolProjection::new(pool()).unwrap();
            assert_eq!(
                p.reconcile(&PoolSnapshot {
                    pool: pool(),
                    through_sequence: 0,
                    active_slots: vec![],
                    mappings: vec![],
                    retained_snapshots: vec![],
                    reusable_slots: vec![],
                    slot_generation_watermarks: watermarks,
                    complete: true,
                    synchronization_uncertain: false,
                }),
                Err(ProjectionError::InvalidSnapshot)
            );
        }
    }

    #[test]
    fn cow_preserves_old_slot_for_snapshot_and_maps_new_slot() {
        let mut p = PoolProjection::new(pool()).unwrap();
        p.apply(&event(1, PoolEvent::SlotAcquired { slot: slot(1, 1) }))
            .unwrap();
        p.apply(&event(2, PoolEvent::SlotAcquired { slot: slot(2, 1) }))
            .unwrap();
        p.apply(&event(
            3,
            PoolEvent::PageMapped {
                page: page(0),
                slot: slot(1, 1),
            },
        ))
        .unwrap();
        p.apply(&event(
            4,
            PoolEvent::SnapshotRetained {
                snapshot_id: 9,
                mappings: vec![(page(0), slot(1, 1))],
            },
        ))
        .unwrap();
        p.apply(&event(
            5,
            PoolEvent::CopyOnWrite {
                page: page(0),
                old: slot(1, 1),
                new: slot(2, 1),
            },
        ))
        .unwrap();
        assert_eq!(p.mappings().get(&page(0)), Some(&slot(2, 1)));
        assert!(
            p.apply(&event(
                6,
                PoolEvent::SlotReusable {
                    slot: slot(1, 1),
                    kind: ReuseKind::PoolCapacityReusable
                }
            ))
            .is_err()
        );
        p.apply(&event(6, PoolEvent::SnapshotReleased { snapshot_id: 9 }))
            .unwrap();
        p.apply(&event(
            7,
            PoolEvent::SlotReusable {
                slot: slot(1, 1),
                kind: ReuseKind::PoolCapacityReusable,
            },
        ))
        .unwrap();
    }

    #[test]
    fn slot_reuse_waits_for_every_retained_snapshot_reference() {
        let mut projection = PoolProjection::new(pool()).unwrap();
        let held_slot = slot(4, 1);
        let held_page = page(9);

        projection
            .apply(&event(1, PoolEvent::SlotAcquired { slot: held_slot }))
            .unwrap();
        projection
            .apply(&event(
                2,
                PoolEvent::PageMapped {
                    page: held_page,
                    slot: held_slot,
                },
            ))
            .unwrap();

        for (sequence, snapshot_id) in [(3, 10), (4, 11)] {
            projection
                .apply(&event(
                    sequence,
                    PoolEvent::SnapshotRetained {
                        snapshot_id,
                        mappings: vec![(held_page, held_slot)],
                    },
                ))
                .unwrap();
        }

        projection
            .apply(&event(
                5,
                PoolEvent::PageUnmapped {
                    page: held_page,
                    prior: held_slot,
                },
            ))
            .unwrap();
        projection
            .apply(&event(6, PoolEvent::SnapshotReleased { snapshot_id: 10 }))
            .unwrap();

        assert_eq!(
            projection.apply(&event(
                7,
                PoolEvent::SlotReusable {
                    slot: held_slot,
                    kind: ReuseKind::PoolCapacityReusable,
                },
            )),
            Err(ProjectionError::SlotStillReferenced)
        );
        assert_eq!(projection.last_sequence(), 6);
        assert!(projection.is_complete());

        projection
            .apply(&event(7, PoolEvent::SnapshotReleased { snapshot_id: 11 }))
            .unwrap();
        projection
            .apply(&event(
                8,
                PoolEvent::SlotReusable {
                    slot: held_slot,
                    kind: ReuseKind::PoolCapacityReusable,
                },
            ))
            .unwrap();

        assert_eq!(
            projection.reusable().get(&held_slot),
            Some(&ReuseKind::PoolCapacityReusable)
        );
    }

    #[test]
    fn reusable_slot_cannot_be_remapped_or_retained() {
        let mut p = PoolProjection::new(pool()).unwrap();
        p.apply(&event(1, PoolEvent::SlotAcquired { slot: slot(1, 1) }))
            .unwrap();
        p.apply(&event(
            2,
            PoolEvent::SlotReusable {
                slot: slot(1, 1),
                kind: ReuseKind::PoolCapacityReusable,
            },
        ))
        .unwrap();

        assert_eq!(
            p.apply(&event(
                3,
                PoolEvent::PageMapped {
                    page: page(0),
                    slot: slot(1, 1),
                },
            )),
            Err(ProjectionError::SlotUnavailable)
        );
        assert_eq!(
            p.apply(&event(
                3,
                PoolEvent::SnapshotRetained {
                    snapshot_id: 7,
                    mappings: vec![(page(0), slot(1, 1))],
                },
            )),
            Err(ProjectionError::SlotUnavailable)
        );
    }

    #[test]
    fn snapshot_restore_reinstates_its_logical_to_physical_mapping() {
        let mut p = PoolProjection::new(pool()).unwrap();
        p.apply(&event(1, PoolEvent::SlotAcquired { slot: slot(1, 1) }))
            .unwrap();
        p.apply(&event(2, PoolEvent::SlotAcquired { slot: slot(2, 1) }))
            .unwrap();
        p.apply(&event(
            3,
            PoolEvent::PageMapped {
                page: page(0),
                slot: slot(1, 1),
            },
        ))
        .unwrap();
        p.apply(&event(
            4,
            PoolEvent::SnapshotRetained {
                snapshot_id: 12,
                mappings: vec![(page(0), slot(1, 1))],
            },
        ))
        .unwrap();
        p.apply(&event(
            5,
            PoolEvent::CopyOnWrite {
                page: page(0),
                old: slot(1, 1),
                new: slot(2, 1),
            },
        ))
        .unwrap();
        p.apply(&event(6, PoolEvent::SnapshotRestored { snapshot_id: 12 }))
            .unwrap();

        assert_eq!(p.mappings().get(&page(0)), Some(&slot(1, 1)));
        assert_eq!(
            p.apply(&event(
                7,
                PoolEvent::SlotReusable {
                    slot: slot(1, 1),
                    kind: ReuseKind::PoolCapacityReusable,
                },
            )),
            Err(ProjectionError::SlotStillReferenced)
        );
        p.apply(&event(7, PoolEvent::SnapshotReleased { snapshot_id: 12 }))
            .unwrap();
        p.apply(&event(
            8,
            PoolEvent::PageUnmapped {
                page: page(0),
                prior: slot(1, 1),
            },
        ))
        .unwrap();
        p.apply(&event(
            9,
            PoolEvent::SlotReusable {
                slot: slot(1, 1),
                kind: ReuseKind::PoolCapacityReusable,
            },
        ))
        .unwrap();
    }

    #[test]
    fn multiple_logical_pages_can_reference_one_physical_lifetime() {
        let mut p = PoolProjection::new(pool()).unwrap();
        p.apply(&event(1, PoolEvent::SlotAcquired { slot: slot(1, 1) }))
            .unwrap();
        p.apply(&event(
            2,
            PoolEvent::PageMapped {
                page: page(0),
                slot: slot(1, 1),
            },
        ))
        .unwrap();
        p.apply(&event(
            3,
            PoolEvent::PageMapped {
                page: page(1),
                slot: slot(1, 1),
            },
        ))
        .unwrap();
        p.apply(&event(
            4,
            PoolEvent::PageUnmapped {
                page: page(0),
                prior: slot(1, 1),
            },
        ))
        .unwrap();
        assert!(
            p.apply(&event(
                5,
                PoolEvent::SlotReusable {
                    slot: slot(1, 1),
                    kind: ReuseKind::PoolCapacityReusable
                }
            ))
            .is_err()
        );
    }

    #[test]
    fn core_projection_preserves_cow_snapshot_versions_and_full_slot_identity() {
        let mut p = PoolProjection::new(pool()).unwrap();
        p.apply(&event(1, PoolEvent::SlotAcquired { slot: slot(1, 4) }))
            .unwrap();
        p.apply(&event(2, PoolEvent::SlotAcquired { slot: slot(2, 9) }))
            .unwrap();
        p.apply(&event(
            3,
            PoolEvent::PageMapped {
                page: page(0),
                slot: slot(1, 4),
            },
        ))
        .unwrap();
        p.apply(&event(
            4,
            PoolEvent::SnapshotRetained {
                snapshot_id: 44,
                mappings: vec![(page(0), slot(1, 4))],
            },
        ))
        .unwrap();
        p.apply(&event(
            5,
            PoolEvent::CopyOnWrite {
                page: page(0),
                old: slot(1, 4),
                new: slot(2, 9),
            },
        ))
        .unwrap();

        let logical_blocks = BTreeMap::from([
            (
                PageVersion {
                    snapshot_id: None,
                    page: page(0),
                },
                logical_block(2),
            ),
            (
                PageVersion {
                    snapshot_id: Some(44),
                    page: page(0),
                },
                logical_block(1),
            ),
        ]);
        let replicas = project_core_replicas(&p, 17, &logical_blocks).unwrap();

        assert_eq!(replicas.len(), 2);
        assert!(replicas.contains(&(
            logical_block(2),
            ReplicaLocation::TensorFoldVulkan {
                runtime_instance: 1,
                arena_generation: 17,
                pool_id: 7,
                pool_generation: 3,
                slot_index: 2,
                slot_generation: 9,
            },
        )));
        assert!(replicas.contains(&(
            logical_block(1),
            ReplicaLocation::TensorFoldVulkan {
                runtime_instance: 1,
                arena_generation: 17,
                pool_id: 7,
                pool_generation: 3,
                slot_index: 1,
                slot_generation: 4,
            },
        )));
    }

    #[test]
    fn core_projection_preserves_multiple_physical_replicas_of_one_block() {
        let mut p = PoolProjection::new(pool()).unwrap();
        p.apply(&event(1, PoolEvent::SlotAcquired { slot: slot(1, 1) }))
            .unwrap();
        p.apply(&event(2, PoolEvent::SlotAcquired { slot: slot(2, 1) }))
            .unwrap();
        p.apply(&event(
            3,
            PoolEvent::PageMapped {
                page: page(0),
                slot: slot(1, 1),
            },
        ))
        .unwrap();
        p.apply(&event(
            4,
            PoolEvent::SnapshotRetained {
                snapshot_id: 8,
                mappings: vec![(page(1), slot(2, 1))],
            },
        ))
        .unwrap();

        let block = logical_block(7);
        let logical_blocks = BTreeMap::from([
            (
                PageVersion {
                    snapshot_id: None,
                    page: page(0),
                },
                block,
            ),
            (
                PageVersion {
                    snapshot_id: Some(8),
                    page: page(1),
                },
                block,
            ),
        ]);
        let replicas = project_core_replicas(&p, 17, &logical_blocks).unwrap();
        assert_eq!(replicas.len(), 2);
        assert!(replicas.iter().all(|(id, _)| *id == block));
    }

    #[test]
    fn core_projection_rejects_one_physical_slot_claimed_by_different_blocks() {
        let mut p = PoolProjection::new(pool()).unwrap();
        p.apply(&event(1, PoolEvent::SlotAcquired { slot: slot(1, 1) }))
            .unwrap();
        p.apply(&event(
            2,
            PoolEvent::PageMapped {
                page: page(0),
                slot: slot(1, 1),
            },
        ))
        .unwrap();
        p.apply(&event(
            3,
            PoolEvent::PageMapped {
                page: page(1),
                slot: slot(1, 1),
            },
        ))
        .unwrap();
        let logical_blocks = BTreeMap::from([
            (
                PageVersion {
                    snapshot_id: None,
                    page: page(0),
                },
                logical_block(1),
            ),
            (
                PageVersion {
                    snapshot_id: None,
                    page: page(1),
                },
                logical_block(2),
            ),
        ]);
        assert_eq!(
            project_core_replicas(&p, 17, &logical_blocks),
            Err(ProjectionError::PhysicalIdentityConflict)
        );
    }

    #[test]
    fn core_projection_fails_closed_for_missing_content_identity_or_incomplete_state() {
        let mut p = PoolProjection::new(pool()).unwrap();
        p.apply(&event(1, PoolEvent::SlotAcquired { slot: slot(1, 1) }))
            .unwrap();
        p.apply(&event(
            2,
            PoolEvent::PageMapped {
                page: page(0),
                slot: slot(1, 1),
            },
        ))
        .unwrap();
        assert_eq!(
            project_core_replicas(&p, 17, &BTreeMap::new()),
            Err(ProjectionError::UnresolvedLogicalPage)
        );
        assert_eq!(
            project_core_replicas(&p, 0, &BTreeMap::new()),
            Err(ProjectionError::InvalidArenaGeneration)
        );

        assert_eq!(
            p.apply(&event(4, PoolEvent::SlotAcquired { slot: slot(2, 1) })),
            Ok(ProjectionOutcome::NeedsSnapshot)
        );
        assert_eq!(
            project_core_replicas(&p, 17, &BTreeMap::new()),
            Err(ProjectionError::IncompleteProjection)
        );
    }

    #[test]
    fn pool_destruction_invalidates_projection_and_uncertain_snapshot_is_rejected() {
        let mut p = PoolProjection::new(pool()).unwrap();
        p.apply(&event(1, PoolEvent::PoolDestroyed)).unwrap();
        assert!(p.is_destroyed());
        assert!(
            p.apply(&event(2, PoolEvent::SlotAcquired { slot: slot(1, 2) }))
                .is_err()
        );

        let mut q = PoolProjection::new(pool()).unwrap();
        assert_eq!(
            q.reconcile(&PoolSnapshot {
                pool: pool(),
                through_sequence: 0,
                active_slots: vec![],
                mappings: vec![],
                retained_snapshots: vec![],
                reusable_slots: vec![],
                slot_generation_watermarks: vec![],
                complete: true,
                synchronization_uncertain: true,
            }),
            Err(ProjectionError::InvalidSnapshot)
        );
    }

    #[test]
    fn snapshot_rejects_two_lifetimes_for_one_physical_slot() {
        let mut p = PoolProjection::new(pool()).unwrap();
        let snapshot = PoolSnapshot {
            pool: pool(),
            through_sequence: 4,
            active_slots: vec![slot(4, 1), slot(4, 2)],
            mappings: vec![],
            retained_snapshots: vec![],
            reusable_slots: vec![],
            slot_generation_watermarks: vec![(4, 1)],
            complete: true,
            synchronization_uncertain: false,
        };
        assert_eq!(
            p.reconcile(&snapshot),
            Err(ProjectionError::InvalidSnapshot)
        );
        assert_eq!(p.last_sequence(), 0);
        assert!(p.is_complete());
    }

    #[test]
    fn snapshot_rejects_reusable_slot_with_conflicting_lifetime() {
        let mut p = PoolProjection::new(pool()).unwrap();
        let snapshot = PoolSnapshot {
            pool: pool(),
            through_sequence: 4,
            active_slots: vec![slot(4, 1)],
            mappings: vec![],
            retained_snapshots: vec![],
            reusable_slots: vec![(slot(4, 2), ReuseKind::PoolCapacityReusable)],
            slot_generation_watermarks: vec![(4, 1)],
            complete: true,
            synchronization_uncertain: false,
        };
        assert_eq!(
            p.reconcile(&snapshot),
            Err(ProjectionError::InvalidSnapshot)
        );
        assert_eq!(p.last_sequence(), 0);
        assert!(p.is_complete());
    }

    #[test]
    fn pool_capacity_reuse_is_not_backing_release() {
        let mut p = PoolProjection::new(pool()).unwrap();
        p.apply(&event(1, PoolEvent::SlotAcquired { slot: slot(1, 1) }))
            .unwrap();
        p.apply(&event(
            2,
            PoolEvent::SlotReusable {
                slot: slot(1, 1),
                kind: ReuseKind::PoolCapacityReusable,
            },
        ))
        .unwrap();
        assert_eq!(
            p.reusable().get(&slot(1, 1)),
            Some(&ReuseKind::PoolCapacityReusable)
        );
    }
    #[test]
    fn authoritative_snapshot_resync_matches_event_replay_after_cow_restore_and_slot_reuse() {
        let events = vec![
            event(1, PoolEvent::SlotAcquired { slot: slot(1, 1) }),
            event(2, PoolEvent::SlotAcquired { slot: slot(2, 1) }),
            event(
                3,
                PoolEvent::PageMapped {
                    page: page(0),
                    slot: slot(1, 1),
                },
            ),
            event(
                4,
                PoolEvent::SnapshotRetained {
                    snapshot_id: 44,
                    mappings: vec![(page(0), slot(1, 1))],
                },
            ),
            event(
                5,
                PoolEvent::CopyOnWrite {
                    page: page(0),
                    old: slot(1, 1),
                    new: slot(2, 1),
                },
            ),
            event(6, PoolEvent::SnapshotRestored { snapshot_id: 44 }),
            event(7, PoolEvent::SnapshotReleased { snapshot_id: 44 }),
            event(
                8,
                PoolEvent::PageUnmapped {
                    page: page(0),
                    prior: slot(1, 1),
                },
            ),
            event(
                9,
                PoolEvent::SlotReusable {
                    slot: slot(1, 1),
                    kind: ReuseKind::PoolCapacityReusable,
                },
            ),
            event(10, PoolEvent::SlotAcquired { slot: slot(1, 2) }),
            event(
                11,
                PoolEvent::PageMapped {
                    page: page(0),
                    slot: slot(1, 2),
                },
            ),
            event(
                12,
                PoolEvent::PageMapped {
                    page: page(1),
                    slot: slot(2, 1),
                },
            ),
        ];

        // The uninterrupted observer consumer is the reference result.
        let mut uninterrupted = PoolProjection::new(pool()).unwrap();
        for envelope in &events {
            assert_eq!(
                uninterrupted.apply(envelope),
                Ok(ProjectionOutcome::Applied)
            );
        }

        // A consumer that loses events fails closed, then replaces its state from
        // the pool owner's authoritative snapshot at sequence 11.
        let mut recovered = PoolProjection::new(pool()).unwrap();
        assert_eq!(recovered.apply(&events[0]), Ok(ProjectionOutcome::Applied));
        assert_eq!(
            recovered.apply(&events[2]),
            Ok(ProjectionOutcome::NeedsSnapshot)
        );
        let authoritative = PoolSnapshot {
            pool: pool(),
            through_sequence: 11,
            active_slots: vec![slot(1, 2), slot(2, 1)],
            mappings: vec![(page(0), slot(1, 2))],
            retained_snapshots: vec![],
            reusable_slots: vec![],
            slot_generation_watermarks: vec![(1, 2), (2, 1)],
            complete: true,
            synchronization_uncertain: false,
        };
        recovered.reconcile(&authoritative).unwrap();
        assert_eq!(recovered.apply(&events[11]), Ok(ProjectionOutcome::Applied));

        assert_eq!(recovered, uninterrupted);
        assert!(recovered.is_complete());
        assert_eq!(recovered.last_sequence(), 12);
        assert_eq!(recovered.mappings().get(&page(0)), Some(&slot(1, 2)));
        assert_eq!(recovered.mappings().get(&page(1)), Some(&slot(2, 1)));

        // The same exact content identities produce the same CoRE replica set
        // regardless of whether state was reached by replay or snapshot repair.
        let logical_blocks = BTreeMap::from([
            (
                PageVersion {
                    snapshot_id: None,
                    page: page(0),
                },
                logical_block(10),
            ),
            (
                PageVersion {
                    snapshot_id: None,
                    page: page(1),
                },
                logical_block(11),
            ),
        ]);
        assert_eq!(
            project_core_replicas(&recovered, 23, &logical_blocks).unwrap(),
            project_core_replicas(&uninterrupted, 23, &logical_blocks).unwrap()
        );
    }

    #[test]
    fn core_projection_canonicalizes_same_content_aliases_on_one_physical_slot() {
        let mut p = PoolProjection::new(pool()).unwrap();
        p.apply(&event(1, PoolEvent::SlotAcquired { slot: slot(7, 1) }))
            .unwrap();
        p.apply(&event(
            2,
            PoolEvent::PageMapped {
                page: page(0),
                slot: slot(7, 1),
            },
        ))
        .unwrap();
        p.apply(&event(
            3,
            PoolEvent::PageMapped {
                page: page(1),
                slot: slot(7, 1),
            },
        ))
        .unwrap();
        p.apply(&event(
            4,
            PoolEvent::SnapshotRetained {
                snapshot_id: 90,
                mappings: vec![(page(0), slot(7, 1)), (page(1), slot(7, 1))],
            },
        ))
        .unwrap();

        let logical_blocks = BTreeMap::from([
            (
                PageVersion {
                    snapshot_id: None,
                    page: page(0),
                },
                logical_block(55),
            ),
            (
                PageVersion {
                    snapshot_id: None,
                    page: page(1),
                },
                logical_block(55),
            ),
            (
                PageVersion {
                    snapshot_id: Some(90),
                    page: page(0),
                },
                logical_block(55),
            ),
            (
                PageVersion {
                    snapshot_id: Some(90),
                    page: page(1),
                },
                logical_block(55),
            ),
        ]);
        let replicas = project_core_replicas(&p, 23, &logical_blocks).unwrap();

        // Four logical aliases/versions resolve to one canonical physical replica.
        assert_eq!(replicas.len(), 1);
        assert!(replicas.contains(&(
            logical_block(55),
            ReplicaLocation::TensorFoldVulkan {
                runtime_instance: pool().runtime_instance,
                arena_generation: 23,
                pool_id: pool().pool_id,
                pool_generation: pool().pool_generation,
                slot_index: 7,
                slot_generation: 1,
            },
        )));
    }

    #[test]
    fn core_projection_rejects_aliases_with_conflicting_content_identity() {
        let mut p = PoolProjection::new(pool()).unwrap();
        p.apply(&event(1, PoolEvent::SlotAcquired { slot: slot(7, 1) }))
            .unwrap();
        p.apply(&event(
            2,
            PoolEvent::PageMapped {
                page: page(0),
                slot: slot(7, 1),
            },
        ))
        .unwrap();
        p.apply(&event(
            3,
            PoolEvent::PageMapped {
                page: page(1),
                slot: slot(7, 1),
            },
        ))
        .unwrap();

        let logical_blocks = BTreeMap::from([
            (
                PageVersion {
                    snapshot_id: None,
                    page: page(0),
                },
                logical_block(55),
            ),
            (
                PageVersion {
                    snapshot_id: None,
                    page: page(1),
                },
                logical_block(56),
            ),
        ]);
        assert_eq!(
            project_core_replicas(&p, 23, &logical_blocks),
            Err(ProjectionError::PhysicalIdentityConflict)
        );
    }
    #[test]
    fn snapshot_rejects_duplicate_active_and_reusable_slot_entries() {
        let mut p = PoolProjection::new(pool()).unwrap();
        let duplicate_active = PoolSnapshot {
            pool: pool(),
            through_sequence: 4,
            active_slots: vec![slot(4, 1), slot(4, 1)],
            mappings: vec![],
            retained_snapshots: vec![],
            reusable_slots: vec![],
            slot_generation_watermarks: vec![(4, 1)],
            complete: true,
            synchronization_uncertain: false,
        };
        assert_eq!(
            p.reconcile(&duplicate_active),
            Err(ProjectionError::InvalidSnapshot)
        );
        assert_eq!(p.last_sequence(), 0);
        assert!(p.is_complete());

        let duplicate_reusable = PoolSnapshot {
            pool: pool(),
            through_sequence: 5,
            active_slots: vec![slot(4, 1)],
            mappings: vec![],
            retained_snapshots: vec![],
            reusable_slots: vec![
                (slot(4, 1), ReuseKind::PoolCapacityReusable),
                (slot(4, 1), ReuseKind::BackingReleased),
            ],
            slot_generation_watermarks: vec![(4, 1)],
            complete: true,
            synchronization_uncertain: false,
        };
        assert_eq!(
            p.reconcile(&duplicate_reusable),
            Err(ProjectionError::InvalidSnapshot)
        );
        assert_eq!(p.last_sequence(), 0);
        assert!(p.is_complete());
    }

    #[test]
    fn authoritative_snapshot_cannot_roll_back_observed_slot_generation() {
        let mut p = PoolProjection::new(pool()).unwrap();
        p.apply(&event(1, PoolEvent::SlotAcquired { slot: slot(4, 3) }))
            .unwrap();
        assert_eq!(
            p.apply(&event(3, PoolEvent::SlotAcquired { slot: slot(5, 1) })),
            Ok(ProjectionOutcome::NeedsSnapshot)
        );

        let stale = PoolSnapshot {
            pool: pool(),
            through_sequence: 8,
            active_slots: vec![slot(4, 2)],
            mappings: vec![],
            retained_snapshots: vec![],
            reusable_slots: vec![],
            slot_generation_watermarks: vec![(4, 2)],
            complete: true,
            synchronization_uncertain: false,
        };
        assert_eq!(p.reconcile(&stale), Err(ProjectionError::InvalidSnapshot));
        assert_eq!(p.last_sequence(), 1);
        assert!(!p.is_complete());
    }
}
