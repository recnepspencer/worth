use super::*;
use worth_store::{
    ReplicaBinding, ReplicaPoint, ReplicaStore, ReplicaTransfer, ReseedReason, StoreSource,
};

fn binding() -> ReplicaBinding {
    ReplicaBinding {
        lineage: cut().lineage,
        release: cut().release,
        member: [3; 32],
        generation: 1,
        channel: [5; 32],
        authority: [6; 32],
    }
}
fn open(disk: &RamDisk) -> ReplicaStore {
    ReplicaStore::open(
        StoreSource::Shared(Arc::new(RamMedia::new(disk))),
        config(1),
        binding(),
    )
    .unwrap()
    .0
}
fn export(store: &Store) -> ReplicaTransfer {
    store
        .replica_base(request(), |dst, request| {
            let mut parts = dst.begin(request)?;
            let page = parts.page(b"root", &[])?;
            parts.finish(
                BackupCut {
                    through: store.last_lsn().get(),
                    epoch: store.epoch().get(),
                    ..cut()
                },
                page,
            )
        })
        .unwrap()
}
fn next(store: &Store, point: ReplicaPoint) -> Result<ReplicaTransfer, Error> {
    store
        .replica_extension(point, |_| Ok::<_, Error>(Default::default()))?
        .ok_or(Error::OutsideCoverage)
}
fn receive(r: &mut ReplicaStore, bytes: &[u8]) -> Result<Option<()>, Error> {
    r.receive(bytes, [8; 32], |_| Ok(((), Default::default())))
}
#[test]
fn replica_retries_gaps_and_rejects_conflicting_duplicate_frames() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    append(&store, 1);
    let base = export(&store);
    let cut = base.point();
    let disk = RamDisk::new();
    let mut replica = open(&disk);
    replica
        .install(&base.into_bytes(), [7; 32], |_| Ok::<_, Error>(()))
        .unwrap();
    // Stage a delayed, conflicting delivery while both sources genuinely
    // match the installed receipt. Reconnect itself is exercised over Net.
    let (fork, _) = open_ram(&RamDisk::new(), config(1));
    append(&fork, 1);
    let _ = fork
        .commit(b"other history", Durability::StrictFullSync, ())
        .unwrap();
    let conflict = next(&fork, replica.point().unwrap()).unwrap().into_bytes();
    append(&store, 2);
    let a = next(&store, replica.point().unwrap()).unwrap();
    let b = next(&store, a.point()).unwrap();
    let end = b.point();
    let (a, b) = (a.into_bytes(), b.into_bytes());
    assert!(matches!(
        receive(&mut replica, &b),
        Err(Error::OutsideCoverage)
    ));
    for i in [0, 1, 21, a.len() - 1] {
        assert!(receive(&mut replica, &a[..i]).is_err());
        assert_eq!(replica.point(), Some(cut));
    }
    assert_eq!(receive(&mut replica, &a).unwrap(), Some(()));
    assert_eq!(receive(&mut replica, &b).unwrap(), Some(()));
    for retry in [&a, &b] {
        assert_eq!(receive(&mut replica, retry).unwrap(), None);
    }
    assert_eq!(replica.point(), Some(end));
    assert!(matches!(next(&fork, end), Err(Error::ArchiveDiverged)));
    append(&fork, 1);
    assert!(matches!(next(&fork, end), Err(Error::ArchiveDiverged)));
    assert!(matches!(
        receive(&mut replica, &conflict),
        Err(Error::ArchiveDiverged)
    ));
    drop(replica);
    let mut replica = open(&disk);
    assert_eq!(replica.reseed(), Some(ReseedReason::Diverged));
    assert!(receive(&mut replica, &b).is_err());
}
#[test]
fn replica_cursor_does_not_prevent_checkpoint_retirement() {
    let (store, _) = open_ram(&RamDisk::new(), config(1).with_segment_bytes(4096));
    append(&store, 1);
    let cut = export(&store).point();
    append(&store, 12);
    let stalled = next(&store, cut).unwrap();
    assert!(
        store
            .checkpoint(&[], store.last_lsn())
            .unwrap()
            .retired_segments
            > 0
    );
    assert!(matches!(
        next(&store, stalled.point()),
        Err(Error::OutsideCoverage)
    ));
    append(&store, 2);
    assert!(store.archive_status().unwrap().is_none());
}

#[test]
fn replica_missing_blob_is_fatal_until_its_frame_is_checkpointed() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    append(&store, 1);
    let cut = export(&store).point();
    append(&store, 1);
    let missing = worth_store::BlobId::from_bytes([42; 32]);
    let send = || store.replica_extension(cut, |_| Ok::<_, Error>([(missing, 1)].into()));
    assert!(matches!(send(), Err(Error::BlobMissing { .. })));
    let covered = store.last_lsn();
    append(&store, 1); // Keep the segment spanning the checkpoint.
    assert_eq!(store.checkpoint(&[], covered).unwrap().retired_segments, 0);
    assert!(matches!(send(), Err(Error::OutsideCoverage)));
}

#[test]
fn durable_history_lookup_checks_each_field_without_reading_the_log() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    append(&store, 1);
    let first = export(&store).point();
    append(&store, 80);
    let tip = export(&store).point();
    drop(store);
    let (store, _) = open_ram(&disk, config(1));
    let before = store.media_counters();
    for point in [first, tip] {
        assert_eq!(store.match_replica(point).unwrap().point(), point);
        for field in [0, 8, 12] {
            let mut bytes = point.to_bytes();
            bytes[field] ^= 2;
            let claim = ReplicaPoint::from_bytes(&bytes).unwrap();
            assert!(matches!(next(&store, claim), Err(Error::ArchiveDiverged)));
        }
    }
    assert!(store
        .replica_extension::<Error>(tip, |_| unreachable!())
        .unwrap()
        .is_none());
    assert_eq!(store.media_counters(), before);
}

#[test]
fn a_different_retransmission_cannot_certify_a_prepared_successor() {
    use worth_store::{FaultEffect, FaultPlan, MediaOp};
    let disk = RamDisk::new();
    let (source, _) = open_ram(&RamDisk::new(), config(1));
    append(&source, 1);
    let mut replica = open(&disk);
    replica
        .install(&export(&source).into_bytes(), [1; 32], |_| {
            Ok::<_, Error>(())
        })
        .unwrap();
    let certified = replica.point().unwrap();
    drop(replica);
    append(&source, 1);
    let transfer = next(&source, certified).unwrap();
    let media = RamMedia::with_faults(
        &disk,
        FaultPlan::crash_at(MediaOp::AtomicReplace, 2, FaultEffect::CrashBefore),
    );
    let (mut replica, _) =
        ReplicaStore::open(StoreSource::Shared(Arc::new(media)), config(1), binding()).unwrap();
    let prepared = transfer.point();
    assert!(receive(&mut replica, &transfer.into_bytes()).is_err());
    drop(replica);
    let mut replica = open(&disk);
    assert_eq!(replica.received(), Some(prepared));
    assert_eq!(replica.point(), Some(certified));
    let (restored, _) = open_ram(&RamDisk::new(), config(1));
    append(&restored, 1);
    let _ = restored
        .commit(b"replacement", Durability::StrictFullSync, ())
        .unwrap();
    let retry = next(&restored, replica.point().unwrap()).unwrap();
    assert!(matches!(
        receive(&mut replica, &retry.into_bytes()),
        Err(Error::ArchiveDiverged)
    ));
    drop(replica);
    let reopened = open(&disk);
    assert_eq!(reopened.point(), Some(certified));
    assert_eq!(reopened.reseed(), Some(ReseedReason::Diverged));
}

#[test]
fn a_successor_of_another_history_at_the_same_position_quarantines_the_follower() {
    let [source, other] = [1, 2].map(|_| open_ram(&RamDisk::new(), config(1)).0);
    append(&source, 1);
    append(&other, 1);
    let disk = RamDisk::new();
    let mut replica = open(&disk);
    let base = export(&source);
    let cut = base.point();
    replica
        .install(&base.into_bytes(), [7; 32], |_| Ok::<_, Error>(()))
        .unwrap();
    append(&source, 1);
    let own = next(&source, cut).unwrap().into_bytes();
    receive(&mut replica, &own).unwrap();
    let tip = replica.point().unwrap();
    let _ = other
        .commit(b"other history", Durability::StrictFullSync, ())
        .unwrap();
    let fork = next(&other, cut).unwrap().point();
    append(&other, 1);
    assert_eq!((fork.lsn(), fork.epoch()), (tip.lsn(), tip.epoch()));
    let graft = next(&other, fork).unwrap().into_bytes();
    assert!(matches!(
        receive(&mut replica, &graft),
        Err(Error::ArchiveDiverged)
    ));
    drop(replica);
    let reopened = open(&disk);
    assert_eq!(reopened.point(), Some(tip));
    assert_eq!(reopened.reseed(), Some(ReseedReason::Diverged));
}

#[test]
fn a_reopened_follower_replays_only_certified_records() {
    use worth_store::{FaultEffect, FaultPlan, MediaOp};
    let disk = RamDisk::new();
    let (source, _) = open_ram(&RamDisk::new(), config(1));
    append(&source, 1);
    let mut replica = open(&disk);
    replica
        .install(&export(&source).into_bytes(), [1; 32], |_| {
            Ok::<_, Error>(())
        })
        .unwrap();
    append(&source, 1);
    let first = next(&source, replica.point().unwrap()).unwrap();
    receive(&mut replica, &first.into_bytes()).unwrap();
    let certified = replica.point().unwrap();
    drop(replica);
    // The next frame reaches the disk whole, but its certificate does not.
    append(&source, 1);
    let transfer = next(&source, certified).unwrap();
    let prepared = transfer.point();
    let media = RamMedia::with_faults(
        &disk,
        FaultPlan::crash_at(MediaOp::AtomicReplace, 2, FaultEffect::CrashBefore),
    );
    let (mut replica, _) =
        ReplicaStore::open(StoreSource::Shared(Arc::new(media)), config(1), binding()).unwrap();
    assert!(receive(&mut replica, &transfer.into_bytes()).is_err());
    drop(replica);
    let (replica, records) = ReplicaStore::open(
        StoreSource::Shared(Arc::new(RamMedia::new(&disk))),
        config(1),
        binding(),
    )
    .unwrap();
    assert_eq!(replica.received(), Some(prepared));
    assert_eq!(replica.point(), Some(certified));
    let replayed: Vec<_> = records.iter().map(|r| r.lsn().get()).collect();
    assert_eq!(replayed, [certified.lsn()]);
}

#[test]
fn a_checkpoint_during_the_base_export_leaves_the_base_usable() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    append(&store, 1);
    let base = store
        .replica_base(request(), |dst, request| {
            let mut parts = dst.begin(request)?;
            let page = parts.page(b"root", &[])?;
            let cut = BackupCut {
                through: store.last_lsn().get(),
                epoch: store.epoch().get(),
                ..cut()
            };
            // The source keeps working while the cut is copied out.
            append(&store, 1);
            store.checkpoint(&[], store.last_lsn())?;
            parts.finish(cut, page)
        })
        .unwrap();
    assert_eq!(base.point().lsn(), 1);
    let mut replica = open(&RamDisk::new());
    replica
        .install(&base.into_bytes(), [7; 32], |_| Ok::<_, Error>(()))
        .unwrap();
    assert_eq!(replica.point().unwrap().lsn(), 1);
}
