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
    ReplicaTransfer::base(request(), |dst, request| {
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
        .replica_extension(binding(), point, |_| Ok::<_, Error>(Default::default()))?
        .ok_or(Error::OutsideCoverage)
}
fn receive(r: &mut ReplicaStore, bytes: &[u8]) -> Result<Option<()>, Error> {
    r.receive(bytes, [8; 32], |_| Ok(((), Default::default())))
}
#[test]
fn replica_gap_is_retriable_but_an_incompatible_history_is_quarantined() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    append(&store, 1);
    let base = export(&store);
    let cut = base.point();
    let disk = RamDisk::new();
    let mut replica = open(&disk);
    replica
        .install(&base.into_bytes(), [7; 32], |_| Ok::<_, Error>(()))
        .unwrap();
    append(&store, 2);
    let a = next(&store, cut).unwrap();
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
    let (fork, _) = open_ram(&RamDisk::new(), config(1));
    append(&fork, 1);
    let _ = fork
        .commit(b"other history", Durability::StrictFullSync, ())
        .unwrap();
    let conflict = next(&fork, cut).unwrap().into_bytes();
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
    assert!(Store::archive_status(store.archive_control())
        .unwrap()
        .is_none());
}

#[test]
fn replica_missing_blob_is_fatal_until_its_frame_is_checkpointed() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    append(&store, 1);
    let cut = export(&store).point();
    append(&store, 1);
    let missing = worth_store::BlobId::from_bytes([42; 32]);
    let send =
        || store.replica_extension(binding(), cut, |_| Ok::<_, Error>([(missing, 1)].into()));
    assert!(matches!(send(), Err(Error::BlobMissing { .. })));
    let covered = store.last_lsn();
    append(&store, 1); // Keep the segment spanning the checkpoint.
    assert_eq!(store.checkpoint(&[], covered).unwrap().retired_segments, 0);
    assert!(matches!(send(), Err(Error::OutsideCoverage)));
}
