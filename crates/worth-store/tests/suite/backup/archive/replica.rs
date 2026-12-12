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
fn install(replica: &mut ReplicaStore, mut base: ReplicaTransfer) {
    let mut stage = Default::default();
    let descriptor = loop {
        let (data, last) = base.part().unwrap();
        if last {
            break data;
        }
        replica.stage(&mut stage, &data).unwrap();
    };
    replica
        .install(stage, &descriptor, [7; 32], |_| Ok::<_, Error>(()))
        .unwrap();
}
fn receive(r: &mut ReplicaStore, bytes: &[u8]) -> Result<Option<()>, Error> {
    r.receive(
        Default::default(),
        bytes,
        [8; 32],
        |_| Ok(((), Default::default())),
        |_, _| Err(Error::ReplicaRole),
    )
}
#[test]
fn replica_retries_gaps_and_rejects_conflicting_duplicate_frames() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    append(&store, 1);
    let base = export(&store);
    let cut = base.point();
    let disk = RamDisk::new();
    let mut replica = open(&disk);
    install(&mut replica, base);
    // Stage a delayed, conflicting delivery while both sources genuinely
    // match the installed receipt. Reconnect itself is exercised over Net.
    let (fork, _) = open_ram(&RamDisk::new(), config(1));
    append(&fork, 1);
    let _ = fork
        .commit(b"other history", Durability::StrictFullSync, ())
        .unwrap();
    let conflict = next(&fork, replica.point().unwrap())
        .unwrap()
        .part()
        .unwrap()
        .0;
    append(&store, 1);
    let mut a = next(&store, cut).unwrap();
    append(&store, 1);
    let mut b = next(&store, a.point()).unwrap();
    let end = b.point();
    let (a, b) = (a.part().unwrap().0, b.part().unwrap().0);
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
    append(&store, 150);
    append(&store, 150);
    let stalled = next(&store, cut).unwrap();
    for _ in 0..5 {
        append(&store, 2);
        store.checkpoint(&[], store.last_lsn()).unwrap();
    }
    append(&store, 2);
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
fn a_well_formed_record_that_disagrees_with_the_source_index_is_local_damage() {
    let disk = RamDisk::new();
    let other = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let (alternate, _) = open_ram(&other, config(1));
    append(&store, 1);
    append(&alternate, 1);
    let receipt = export(&store).point();
    let _ = store
        .commit(b"first", Durability::StrictFullSync, ())
        .unwrap();
    let _ = alternate
        .commit(b"other", Durability::StrictFullSync, ())
        .unwrap();
    let file = RamMedia::new(&disk).list("wal").unwrap().pop().unwrap();
    let name = format!("wal/{file}");
    let original = disk.contents(&name).unwrap();
    let replacement = other.contents(&name).unwrap();
    assert_eq!(original.len(), replacement.len());
    assert!(disk.corrupt(&name, 0, &replacement));
    // The record is intact, including its checksum, but it was never committed here.
    assert_eq!(
        store.read_durable_range(1, 2).unwrap().records().unwrap()[0].payload(),
        b"other"
    );
    assert!(matches!(
        store.verify_replica_tail(),
        Err(Error::Corrupt { .. })
    ));
    assert!(matches!(next(&store, receipt), Err(Error::Corrupt { .. })));
    assert!(disk.corrupt(&name, 0, &original));
    store.verify_replica_tail().unwrap();
    assert_eq!(
        next(&store, receipt).unwrap().point(),
        export(&store).point()
    );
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
    install(&mut replica, export(&source));
    let certified = replica.point().unwrap();
    drop(replica);
    append(&source, 1);
    let mut transfer = next(&source, certified).unwrap();
    let media = RamMedia::with_faults(
        &disk,
        FaultPlan::crash_at(MediaOp::AtomicReplace, 2, FaultEffect::CrashBefore),
    );
    let (mut replica, _) =
        ReplicaStore::open(StoreSource::Shared(Arc::new(media)), config(1), binding()).unwrap();
    let prepared = transfer.point();
    assert!(receive(&mut replica, &transfer.part().unwrap().0).is_err());
    drop(replica);
    let mut replica = open(&disk);
    assert_eq!(replica.received(), Some(prepared));
    assert_eq!(replica.point(), Some(certified));
    let (restored, _) = open_ram(&RamDisk::new(), config(1));
    append(&restored, 1);
    let _ = restored
        .commit(b"replacement", Durability::StrictFullSync, ())
        .unwrap();
    let mut retry = next(&restored, replica.point().unwrap()).unwrap();
    assert!(matches!(
        receive(&mut replica, &retry.part().unwrap().0),
        Err(Error::ArchiveDiverged)
    ));
    drop(replica);
    let reopened = open(&disk);
    assert_eq!(reopened.point(), Some(certified));
    assert_eq!(reopened.reseed(), Some(ReseedReason::Diverged));
}

#[test]
fn replica_batches_and_compacts_the_certified_log_on_reopen() {
    let (source, _) = open_ram(&RamDisk::new(), config(1));
    append(&source, 1);
    let disk = RamDisk::new();
    let mut replica = open(&disk);
    install(&mut replica, export(&source));
    for _ in 0..4096 {
        let _ = source
            .commit(b"frame", Durability::StrictFullSync, ())
            .unwrap();
    }
    let mut groups = 0;
    while replica.point().unwrap().lsn() < 4097 {
        let mut group = next(&source, replica.point().unwrap()).unwrap();
        let (descriptor, last) = group.part().unwrap();
        assert!(last);
        let count = replica
            .receive(
                Default::default(),
                &descriptor,
                [2; 32],
                |records| Ok::<_, Error>((records.len(), Default::default())),
                |_, pages| pages.write(b"new root", &[]),
            )
            .unwrap()
            .unwrap();
        assert!(count > 1);
        groups += 1;
    }
    assert!(groups <= 32);
    let tip = replica.point();
    drop(replica);
    disk.crash();
    let (replica, records) = ReplicaStore::open(
        StoreSource::Shared(Arc::new(RamMedia::new(&disk))),
        config(1),
        binding(),
    )
    .unwrap();
    assert!(records.is_empty());
    assert_eq!(replica.point(), tip);
    let (reader, roots) = replica.checkpoint();
    assert_eq!(reader.checkpoint_lsn(), 4097);
    assert_eq!(&*reader.read(roots[0]).unwrap(), b"new root");
}

#[test]
fn a_torn_or_unconfirmed_group_retries_with_a_longer_source_tip() {
    use worth_store::{FaultEffect, FaultPlan, MediaOp};
    for (plan, complete) in [
        (
            FaultPlan::crash_at(MediaOp::Append, 1, FaultEffect::TornWrite { keep: 1500 }),
            false,
        ),
        (
            FaultPlan::crash_at(MediaOp::AtomicReplace, 2, FaultEffect::CrashBefore),
            true,
        ),
    ] {
        let disk = RamDisk::new();
        let (source, _) = open_ram(&RamDisk::new(), config(1));
        append(&source, 1);
        let mut replica = open(&disk);
        install(&mut replica, export(&source));
        let cut = replica.point().unwrap();
        drop(replica);
        append(&source, 3);
        let mut group = next(&source, cut).unwrap();
        let media = RamMedia::with_faults(&disk, plan);
        let (mut replica, _) =
            ReplicaStore::open(StoreSource::Shared(Arc::new(media)), config(1), binding()).unwrap();
        assert!(receive(&mut replica, &group.part().unwrap().0).is_err());
        drop(replica);
        let mut replica = open(&disk);
        assert_eq!(replica.point(), Some(cut));
        assert_eq!(
            replica.received(),
            Some(if complete { group.point() } else { cut })
        );
        append(&source, 1);
        let mut longer = next(&source, cut).unwrap();
        assert_eq!(
            receive(&mut replica, &longer.part().unwrap().0).unwrap(),
            Some(())
        );
        drop(replica);
        disk.crash();
        let (replica, records) = ReplicaStore::open(
            StoreSource::Shared(Arc::new(RamMedia::new(&disk))),
            config(1),
            binding(),
        )
        .unwrap();
        assert_eq!(replica.point(), Some(longer.point()));
        assert_eq!(records.len(), 4);
    }
}
