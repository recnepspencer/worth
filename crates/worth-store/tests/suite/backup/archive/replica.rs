mod multi_part;
mod resume_and_refusal;
use super::*;
use worth_store::{
    ExportCursor, ReplicaBinding, ReplicaStore, ReplicaTransfer, ReseedReason, StoreSource,
};

fn binding() -> ReplicaBinding {
    ReplicaBinding {
        lineage: cut().lineage,
        release: cut().release,
        member: [3; 32],
        generation: 1,
        channel: ATTEMPT,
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
fn export(store: &Store) -> (ExportCursor, ReplicaTransfer) {
    ExportCursor::base_part(store, binding(), request().deployment, |dst, request| {
        let mut parts = dst.begin(request)?;
        let page = parts.page(b"root", &[])?;
        parts.finish(
            &store.covered_range(u64::MAX)?,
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
fn next(store: &Store, cursor: &mut ExportCursor) -> Result<ReplicaTransfer, Error> {
    cursor.resume(cursor.offered().unwrap())?;
    store
        .covered_range(u64::MAX)?
        .replica_extension_part(cursor, |_| Ok::<_, Error>(Default::default()))?
        .ok_or(Error::OutsideCoverage)
}
fn receive(r: &mut ReplicaStore, bytes: &[u8]) -> Result<Option<()>, Error> {
    r.receive(bytes, [8; 32], |_| Ok(((), Default::default())))
}
#[test]
fn replica_gap_is_retriable_but_an_incompatible_history_is_quarantined() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    append(&store, 1);
    let (mut cursor, base) = export(&store);
    let cut = base.point();
    let disk = RamDisk::new();
    let mut replica = open(&disk);
    replica
        .install(&base.into_bytes(), [7; 32], |_| Ok::<_, Error>(()))
        .unwrap();
    append(&store, 2);
    let a = next(&store, &mut cursor).unwrap();
    let b = next(&store, &mut cursor).unwrap();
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
    let (mut other, _) = export(&fork);
    let _ = fork
        .commit(b"other history", Durability::StrictFullSync, ())
        .unwrap();
    let conflict = next(&fork, &mut other).unwrap().into_bytes();
    assert!(matches!(
        receive(&mut replica, &conflict),
        Err(Error::ArchiveDiverged)
    ));
    drop(replica);
    let mut replica = open(&disk);
    assert_eq!(replica.reseed(), Some(ReseedReason::Diverged));
    assert!(receive(&mut replica, &b).is_err());
}
/// Restart recovery owns every interrupted receive: the prepared point is
/// adopted only with its frame, a torn frame is cut, and a retry converges.
#[test]
fn a_receive_interrupted_at_any_write_restarts_at_one_point_and_converges() {
    use FaultEffect::{CrashAfter, CrashBefore, TornWrite};
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    append(&store, 1);
    let (mut cursor, base) = export(&store);
    append(&store, 2);
    let (a, b) = (
        next(&store, &mut cursor).unwrap(),
        next(&store, &mut cursor).unwrap(),
    );
    let (mid, end) = (a.point(), b.point());
    let (base, a, b) = (base.into_bytes(), a.into_bytes(), b.into_bytes());
    let mut interrupted = 0;
    for op in [
        MediaOp::Append,
        MediaOp::Sync,
        MediaOp::AtomicReplace,
        MediaOp::Truncate,
    ] {
        for (n, effect) in (1..=4).flat_map(|n| {
            [CrashBefore, CrashAfter, TornWrite { keep: 30 }].map(|effect| (n, effect))
        }) {
            let disk = RamDisk::new();
            let mut replica = open(&disk);
            replica
                .install(&base, [7; 32], |_| Ok::<_, Error>(()))
                .unwrap();
            receive(&mut replica, &a).unwrap();
            drop(replica);
            let faulty = RamMedia::with_faults(&disk, FaultPlan::crash_at(op, n, effect));
            let source = StoreSource::Shared(Arc::new(faulty));
            if let Ok((mut replica, _)) = ReplicaStore::open(source, config(1), binding()) {
                interrupted += usize::from(receive(&mut replica, &b).is_err());
            }
            disk.crash();
            let case = format!("{op:?} {n} {effect:?}");
            let mut replica = open(&disk);
            assert!([Some(mid), Some(end)].contains(&replica.point()), "{case}");
            receive(&mut replica, &b).expect(&case);
            assert_eq!(receive(&mut replica, &a).expect(&case), None, "{case}");
            drop(replica);
            let source = StoreSource::Shared(Arc::new(RamMedia::new(&disk)));
            let (replica, records) = ReplicaStore::open(source, config(1), binding()).unwrap();
            assert_eq!((replica.point(), records.len()), (Some(end), 2), "{case}");
        }
    }
    assert!(
        interrupted >= 9,
        "only {interrupted} faults landed inside receive"
    );
}

#[test]
fn replica_cursor_does_not_prevent_checkpoint_retirement() {
    let (store, _) = open_ram(&RamDisk::new(), config(1).with_segment_bytes(4096));
    append(&store, 1);
    let (mut cursor, _) = export(&store);
    append(&store, 12);
    let _stalled = next(&store, &mut cursor).unwrap();
    assert!(
        store
            .checkpoint(&[], store.last_lsn())
            .unwrap()
            .retired_segments
            > 0
    );
    assert!(matches!(
        next(&store, &mut cursor),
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
    let (mut cursor, _) = export(&store);
    append(&store, 1);
    let missing = worth_store::BlobId::from_bytes([42; 32]);
    cursor.resume(cursor.offered().unwrap()).unwrap();
    let mut send = || {
        store
            .covered_range(u64::MAX)?
            .replica_extension_part(&mut cursor, |_| Ok::<_, Error>([(missing, 1)].into()))
    };
    assert!(matches!(send(), Err(Error::BlobMissing { .. })));
    let covered = store.last_lsn();
    append(&store, 1); // Keep the segment spanning the checkpoint.
    assert_eq!(store.checkpoint(&[], covered).unwrap().retired_segments, 0);
    assert!(matches!(send(), Err(Error::OutsideCoverage)));
}

#[test]
fn damaged_uncovered_tail_reuses_position_but_never_the_export_cursor() {
    // The intact twin supplies a genuine receipt for the discarded suffix.
    let (twin, _) = open_ram(&RamDisk::new(), config(1));
    append(&twin, 1);
    let (mut old, base) = export(&twin);
    let mut follower = open(&RamDisk::new());
    follower
        .install(&base.into_bytes(), [7; 32], |_| Ok::<_, Error>(()))
        .unwrap();
    append(&twin, 1);
    let stale = next(&twin, &mut old).unwrap();
    let point = stale.point();
    receive(&mut follower, &stale.into_bytes()).unwrap();
    old.resume(point).unwrap();

    let disk = RamDisk::new();
    // Crash before the second commit publishes its durable_tail floor, leaving
    // WAL frame 2 written and synced on disk but uncovered.
    let media = crate::ScriptedMedia::new(RamMedia::new(&disk)).stopping_at_named(
        MediaOp::Write,
        |name| name == "durable_tail",
        2,
        None,
    );
    let (source, _) = Store::open(media, config(1)).unwrap();
    append(&source, 1);
    let (mut cursor, seed) = export(&source);
    cursor.resume(seed.point()).unwrap();
    assert!(source
        .commit(&[0; 1200], Durability::StrictFullSync, ())
        .is_err());
    drop(source);
    let wal = "wal/0000000000000001.wal";
    let tail = disk.contents(wal).unwrap();
    assert!(disk.corrupt(wal, tail.len() - 1, &[tail[tail.len() - 1] ^ 1]));
    let (source, _) = open_ram(&disk, config(1));
    assert_eq!(source.last_lsn().get(), 1);
    let _ = source
        .commit(b"replacement", Durability::StrictFullSync, ())
        .unwrap();
    assert_eq!(source.last_lsn().get(), point.lsn());
    assert_ne!(source.epoch().get(), point.epoch());
    for stale in [&mut cursor, &mut old] {
        assert!(matches!(
            source
                .covered_range(2)
                .unwrap()
                .replica_extension_part(stale, |_| Ok::<_, Error>(Default::default())),
            Err(Error::OutsideCoverage)
        ));
    }
    let (mut fresh, new) = export(&source);
    fresh.resume(new.point()).unwrap();
    assert_eq!(fresh.resume(point), Err(Error::OutsideCoverage));
    for offset in [8, 12] {
        let mut bytes = new.point().to_bytes();
        bytes[offset] ^= 1;
        let mismatch = worth_store::ReplicaPoint::from_bytes(&bytes).unwrap();
        assert_eq!(fresh.resume(mismatch), Err(Error::OutsideCoverage));
        assert_eq!(fresh.acknowledged(), Some(new.point()));
    }
    assert_eq!(follower.point(), Some(point));
}

#[test]
fn one_inventory_rehydrates_the_same_pages_and_chunked_blobs_on_both_paths() {
    let (source, _) = open_ram(&RamDisk::new(), config(1));
    append(&source, 1);
    let bytes = vec![37; 130_000];
    let id = source.blobs().put(&bytes).unwrap();
    let publish = |dst: &mut BackupArchive, req| {
        let mut parts = dst.begin(req)?;
        let child = parts.page(b"child", &[])?;
        let top = parts.page(b"root", &[child, child])?;
        parts.blob(source.blobs().reader(id)?)?;
        parts.finish(
            &source.covered_range(1)?,
            BackupCut {
                through: 1,
                ..cut()
            },
            top,
        )
    };
    let mut dst = archive(&RamDisk::new());
    let receipt = publish(&mut dst, request()).unwrap();
    let offline = dst.verify_base(receipt.id, request().limits).unwrap();
    let (_, packet) =
        ExportCursor::base_part(&source, binding(), request().deployment, publish).unwrap();
    let disk = RamDisk::new();
    let mut follower = open(&disk);
    follower
        .install(&packet.into_bytes(), [1; 32], |chain| {
            assert_eq!(chain.base().receipt().id, offline.base().receipt().id);
            assert_eq!(chain.base().page_count(), 2);
            assert_eq!(chain.base().blobs(), offline.base().blobs());
            Ok::<_, Error>(())
        })
        .unwrap();
    drop(follower);
    assert_eq!(open(&disk).checkpoint().0.read_blob(id).unwrap(), bytes);
}

#[test]
fn configured_checkpoint_inventory_exceeds_the_default_on_both_sides() {
    let expanded = worth_store::ReplicaConfig::new()
        .with_recovery_limits(33_025, 2 << 30, 4 << 30)
        .unwrap();
    let wide = config(1).with_replica(expanded);
    // Removing each scratch object syncs the directory. RamDisk copies the entire namespace per sync.
    let dir = crate::scratch_dir("replica-inventory");
    let (store, _) = Store::open(worth_store::FsMedia::open(&dir).unwrap(), wide.clone()).unwrap();
    append(&store, 1);
    let (_, transfer) =
        ExportCursor::base_part(&store, binding(), request().deployment, |dst, req| {
            let mut parts = dst.begin(req)?;
            let mut groups = Vec::new();
            for group in 0..256u32 {
                let children = (0..128)
                    .map(|i| parts.page(&(group * 128 + i).to_le_bytes(), &[]))
                    .collect::<Result<Vec<_>, _>>()?;
                groups.push(parts.page(b"group", &children)?);
            }
            let top = parts.page(b"root", &groups)?;
            parts.finish(
                &store.covered_range(1)?,
                BackupCut {
                    through: 1,
                    ..cut()
                },
                top,
            )
        })
        .unwrap();
    let point = transfer.point();
    let bytes = transfer.into_bytes();
    let mut small = open(&RamDisk::new());
    assert!(matches!(
        small.install(&bytes, [1; 32], |_| Ok::<_, Error>(())),
        Err(Error::TooLarge {
            bytes: 33_025,
            limit: 32_768
        })
    ));
    assert_eq!(small.point(), None);
    let media = Arc::new(RamMedia::new(&RamDisk::new()));
    let (mut replica, _) = ReplicaStore::open(StoreSource::Shared(media), wide, binding()).unwrap();
    replica
        .install(&bytes, [1; 32], |verified| {
            assert_eq!(verified.base().page_count(), 33_025);
            Ok::<_, Error>(())
        })
        .unwrap();
    assert_eq!(replica.point(), Some(point));
}

#[test]
fn replica_limits_reject_invalid_values_and_bound_packed_bytes() {
    let cfg = worth_store::ReplicaConfig::new();
    for (parts, bytes, logical) in [
        (0, 1, 1),
        (1, 0, 1),
        (1, 1, 0),
        (1, u64::MAX, 1),
        (u64::MAX, 1, 1),
    ] {
        assert!(matches!(
            cfg.with_recovery_limits(parts, bytes, logical),
            Err(Error::InvalidConfig { .. })
        ));
    }
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    append(&store, 1);
    let (_, base) = export(&store);
    let bytes = base.into_bytes();
    let media = Arc::new(RamMedia::new(&RamDisk::new()));
    let limit = bytes.len() as u64 - 6; // packet tag, CRC and one byte short
    let cfg = config(1).with_replica(cfg.with_recovery_limits(1, limit, 1).unwrap());
    let (mut replica, _) = ReplicaStore::open(StoreSource::Shared(media), cfg, binding()).unwrap();
    assert!(
        matches!(replica.install(&bytes, [1; 32], |_| Ok::<_, Error>(())),
        Err(Error::TooLarge { limit: cap, .. }) if cap == limit)
    );
    assert_eq!(replica.point(), None);
}
