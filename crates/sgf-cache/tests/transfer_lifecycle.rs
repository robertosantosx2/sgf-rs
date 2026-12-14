use sgf_cache::{
    reachable_frontier, Digest, LogicalBlockId, NamespaceDigest, ReplicaLocation,
    ResidencyDirectory, TransferPhase, TransferTxn,
};
use std::collections::BTreeSet;

fn block(value: u8) -> LogicalBlockId {
    LogicalBlockId {
        namespace: NamespaceDigest(Digest([1; 32])),
        prefix_digest: Digest([value; 32]),
    }
}

fn hbm(instance: u32, allocation: u64, generation: u64) -> ReplicaLocation {
    ReplicaLocation::InstanceHbm {
        instance,
        allocation,
        generation,
    }
}

fn host(object: u64, generation: u64) -> ReplicaLocation {
    ReplicaLocation::Host { object, generation }
}

#[test]
fn transfer_publishes_destination_before_source_can_be_reclaimed() {
    let id = block(7);
    let source = hbm(0, 10, 4);
    let destination = host(20, 4);
    let mut directory = ResidencyDirectory::default();
    directory.register(id, source.clone());
    assert!(directory.pin(id, source.clone()));

    let mut transfer = TransferTxn::begin(source.clone(), destination.clone(), 4);
    assert!(transfer.commit_to_directory(4, id, &mut directory));
    assert_eq!(transfer.phase(), TransferPhase::Committed);
    assert!(
        directory
            .get(&id)
            .unwrap()
            .replicas()
            .any(|item| item == &source)
    );
    assert!(
        directory
            .get(&id)
            .unwrap()
            .replicas()
            .any(|item| item == &destination)
    );

    assert!(!directory.remove_generation(&id, &source));
    assert!(directory.unpin(&id, &source));
    assert!(directory.remove_generation(&id, &source));
    assert_eq!(directory.logical_blocks(), 1);
}

#[test]
fn stale_generation_does_not_publish_destination() {
    let id = block(8);
    let source = hbm(0, 11, 5);
    let destination = host(21, 5);
    let mut directory = ResidencyDirectory::default();
    directory.register(id, source.clone());
    assert!(directory.pin(id, source.clone()));

    let mut transfer = TransferTxn::begin(source.clone(), destination.clone(), 5);
    assert!(!transfer.commit_to_directory(4, id, &mut directory));
    assert_eq!(transfer.phase(), TransferPhase::InFlight);
    assert_eq!(directory.get(&id).unwrap().replicas().count(), 1);
    assert!(
        !directory
            .get(&id)
            .unwrap()
            .replicas()
            .any(|item| item == &destination)
    );
}

#[test]
fn transfer_abort_keeps_source_and_prevents_later_commit() {
    let id = block(9);
    let source = hbm(1, 12, 6);
    let destination = host(22, 6);
    let mut directory = ResidencyDirectory::default();
    directory.register(id, source.clone());
    assert!(directory.pin(id, source.clone()));

    let mut transfer = TransferTxn::begin(source.clone(), destination.clone(), 6);
    assert!(transfer.abort());
    assert_eq!(transfer.phase(), TransferPhase::Aborted);
    assert!(!transfer.commit_to_directory(6, id, &mut directory));
    assert_eq!(directory.get(&id).unwrap().replicas().count(), 1);
    assert!(
        directory
            .get(&id)
            .unwrap()
            .replicas()
            .any(|item| item == &source)
    );
}

#[test]
fn duplicate_reclamation_skips_pinned_replica() {
    let id = block(10);
    let pinned = hbm(0, 13, 7);
    let reclaimable = hbm(1, 14, 7);
    let mut directory = ResidencyDirectory::default();
    directory.register(id, pinned.clone());
    directory.register(id, reclaimable.clone());
    assert!(directory.pin(id, pinned.clone()));

    assert_eq!(
        directory.reclaim_duplicate_hbm(&id),
        Some(reclaimable)
    );
    assert_eq!(directory.get(&id).unwrap().replicas().count(), 1);
    assert!(!directory.evict_unpinned_replica(&id, &pinned));
    assert!(directory.unpin(&id, &pinned));
    assert!(directory.evict_unpinned_replica(&id, &pinned));
    assert_eq!(directory.logical_blocks(), 0);
}

#[test]
fn reachable_frontier_stops_at_first_missing_block() {
    let request = [block(1), block(2), block(3), block(4)];
    let reachable = BTreeSet::from([request[0], request[2], request[3]]);
    assert_eq!(reachable_frontier(&request, &reachable), 1);
}
