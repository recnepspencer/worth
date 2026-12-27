mod chunked_records;
mod integrity;
mod maintenance;
mod replica;
use super::*;
use worth_store::{ArchiveEnd, ArchivePlan, ArchiveState, ArchiveStatus, Durability, Store};

fn plan(cap: u64) -> ArchivePlan {
    ArchivePlan {
        archive_id: [8; 32],
        request: request(),
        hold_bytes_cap: cap,
        max_frames_per_range: 16,
    }
}

fn start(store: &Store, dst: &mut BackupArchive, cap: u64) -> BackupReceipt {
    let plan = plan(cap);
    let reservation = store
        .prepare_archive(plan, cut().lineage, cut().release)
        .unwrap();
    let published = reservation.publish(&[]).unwrap();
    let mut parts = dst.begin(request()).unwrap();
    let page = parts.page(b"root", &[]).unwrap();
    parts
        .finish(
            &store.covered_range(u64::MAX).unwrap(),
            BackupCut {
                through: published.lsn.get(),
                epoch: store.epoch().get(),
                generation: published.generation,
                ..cut()
            },
            page,
        )
        .unwrap()
}

fn step(dst: &mut BackupArchive, store: &Store, limit: u64) -> Result<ArchiveStatus, Error> {
    dst.archive_step(&store.covered_range(u64::MAX)?, limit, |_| {
        Ok(Default::default())
    })
}

fn archive(disk: &RamDisk) -> BackupArchive {
    BackupArchive::on_media(Arc::new(RamMedia::new(disk)), DirectoryMode::CreateOnly).unwrap()
}

fn append(store: &Store, n: u8) {
    for i in 0..n {
        let _ = store
            .commit(&vec![i; 1200], Durability::StrictFullSync, ())
            .unwrap();
    }
}

#[test]
fn visible_successor_requires_its_original_span_after_two_uncertain_flushes() {
    for lost in [false, true] {
        let source = RamDisk::new();
        let sink = RamDisk::new();
        let config = config(1).with_segment_bytes(4096);
        let (store, _) = open_ram(&source, config.clone());
        let receipt = start(&store, &mut archive(&sink), 1 << 20);
        Store::activate_archive(store.archive_control(), &receipt).unwrap();
        append(&store, 7);
        for _ in 0..2 {
            assert!(step(
                &mut uncertain(&sink, DirectoryMode::ExistingOnly),
                &store,
                7
            )
            .is_err());
            assert_eq!(
                Store::archive_status(store.archive_control())
                    .unwrap()
                    .unwrap()
                    .acknowledged
                    .unwrap()
                    .through(),
                0
            );
            assert!(matches!(
                store.checkpoint(&[], store.last_lsn()),
                Err(Error::ArchiveBehind)
            ));
            assert_eq!(
                store
                    .covered_range(u64::MAX)
                    .unwrap()
                    .read(0, 7)
                    .unwrap()
                    .records()
                    .unwrap()
                    .len(),
                7
            );
        }
        append(&store, 4);
        drop(store);
        source.crash();
        if lost {
            sink.crash();
        }
        let (store, recovery) = open_ram(&source, config.clone());
        assert_eq!(recovery.records().len(), 11);
        let mut dst = reopen(&sink);
        if !lost {
            assert_eq!(
                step(&mut dst, &store, 3),
                Err(Error::ArchiveLimit { required: 7 })
            );
        }
        let ack = step(&mut dst, &store, 11).unwrap().acknowledged.unwrap();
        assert_eq!(ack.through(), if lost { 11 } else { 7 });
        assert_eq!(
            Store::activate_archive(store.archive_control(), &receipt)
                .unwrap()
                .acknowledged,
            Some(ack)
        );
        let tip = step(&mut dst, &store, 11).unwrap().acknowledged.unwrap();
        assert_eq!(tip.through(), 11);
        store.checkpoint(&[], store.last_lsn()).unwrap();
        drop(store);
        drop(dst);
        source.crash();
        sink.crash();
        let (store, recovery) = open_ram(&source, config);
        assert!(recovery.records().is_empty());
        assert_eq!(
            Store::archive_status(store.archive_control())
                .unwrap()
                .unwrap()
                .acknowledged,
            Some(tip)
        );
        let chain = reopen(&sink)
            .verify_chain(tip, RecoveryLimits::default())
            .unwrap();
        assert_eq!(chain.records().len(), 11);
        assert_eq!(chain.records()[6].payload(), vec![6; 1200]);
    }
}

#[test]
fn physical_cap_includes_roll_header_and_reserves_turnover() {
    let (store, _) = open_ram(&RamDisk::new(), config(1).with_segment_bytes(4096));
    let sink = RamDisk::new();
    let mut dst = archive(&sink);
    let cap = 4096 + 80 + 4 * 1224;
    let receipt = start(&store, &mut dst, cap);
    assert_eq!(step(&mut dst, &store, 1), Err(Error::ArchiveState));
    assert_eq!(
        store.end_archive([8; 32], ArchiveEnd::Drain),
        Err(Error::ArchiveState)
    );
    Store::activate_archive(store.archive_control(), &receipt).unwrap();
    append(&store, 4);
    let status = Store::archive_status(store.archive_control())
        .unwrap()
        .unwrap();
    assert_eq!(status.held_bytes, cap - 4096);
    assert!(matches!(
        store.commit(b"x", Durability::StrictFullSync, ()),
        Err(Error::ArchivePressure)
    ));
    assert_eq!(store.last_lsn().get(), 4);
    assert!(dst.verify(receipt.id, RecoveryLimits::default()).is_ok());
    assert_eq!(
        store.end_archive([8; 32], ArchiveEnd::Drain),
        Err(Error::ArchiveBehind)
    );
    let cursor = store.covered_range(u64::MAX).unwrap().read(1, 4).unwrap();
    step(&mut dst, &store, 4).unwrap();
    assert_eq!(
        store
            .checkpoint(&[], store.last_lsn())
            .unwrap()
            .retired_segments,
        0
    );
    assert_eq!(cursor.records().unwrap().len(), 3);
    drop(cursor);
    assert_eq!(
        store
            .checkpoint(&[], store.last_lsn())
            .unwrap()
            .retired_segments,
        2
    );
    assert_eq!(
        Store::archive_status(store.archive_control())
            .unwrap()
            .unwrap()
            .held_bytes,
        40
    );
    assert_eq!(
        store.end_archive([8; 32], ArchiveEnd::Drain).unwrap().state,
        ArchiveState::Drained
    );
    append(&store, 5);
}

#[test]
fn conflicting_descriptor_is_never_repaired_by_overwrite() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    let sink = RamDisk::new();
    let receipt = start(&store, &mut archive(&sink), 1 << 20);
    Store::activate_archive(store.archive_control(), &receipt).unwrap();
    append(&store, 2);
    assert!(step(
        &mut uncertain(&sink, DirectoryMode::ExistingOnly),
        &store,
        2
    )
    .is_err());
    let name = RamMedia::new(&sink)
        .list("")
        .unwrap()
        .into_iter()
        .find(|n| n.ends_with("-range"))
        .unwrap();
    let mut bytes = sink.contents(&name).unwrap();
    assert_eq!(&bytes[..8], b"WRTRNGE1");
    // Damage the interval digest and the local predecessor trailer independently.
    for at in [331, bytes.len() - 1] {
        bytes[at] ^= 1;
        assert!(sink.corrupt(&name, 0, &bytes));
        let mut dst = reopen(&sink);
        assert_eq!(step(&mut dst, &store, 2), Err(Error::ArchiveDiverged));
        assert_eq!(sink.contents(&name).unwrap(), bytes);
        bytes[at] ^= 1;
    }
    assert_eq!(
        store
            .end_archive([8; 32], ArchiveEnd::BreakCoverage)
            .unwrap()
            .state,
        ArchiveState::Broken
    );
    store.checkpoint(&[], store.last_lsn()).unwrap();
}

#[test]
fn archive_start_recovery_requires_custody_and_activation_never_rewinds() {
    for effect in [FaultEffect::CrashBefore, FaultEffect::CrashAfter] {
        let source = RamDisk::new();
        let sink = RamDisk::new();
        let (store, _) = open_ram(&source, config(1));
        let saved = start(&store, &mut archive(&sink), 1 << 20).id.to_bytes();
        drop(store);
        source.crash();
        let (store, _) = open_ram(&source, config(1));
        assert_eq!(
            Store::archive_status(store.archive_control())
                .unwrap()
                .unwrap()
                .state,
            ArchiveState::Starting
        );
        assert_eq!(
            store.checkpoint(&[], store.last_lsn()),
            Err(Error::ArchiveBehind)
        );
        drop(store);
        source.crash();
        let mut dst = reopen(&sink);
        let readback = dst
            .verify(BackupId::from_bytes(saved), RecoveryLimits::default())
            .unwrap()
            .receipt();
        let confirmed = dst
            .confirm_completion(BackupId::from_bytes(saved), RecoveryLimits::default())
            .unwrap();
        let faults = FaultPlan::crash_at(MediaOp::AtomicReplace, 2, effect);
        let (store, _) = Store::open(RamMedia::with_faults(&source, faults), config(1)).unwrap();
        assert_eq!(
            Store::activate_archive(store.archive_control(), &readback),
            Err(Error::ArchiveState)
        );
        let mut foreign = confirmed;
        foreign.cut.lineage = [9; 32];
        assert_eq!(
            Store::activate_archive(store.archive_control(), &foreign),
            Err(Error::ArchiveState)
        );
        assert!(Store::activate_archive(store.archive_control(), &confirmed).is_err());
        drop(store);
        let (store, _) = open_ram(&source, config(1));
        let observed = Store::archive_status(store.archive_control())
            .unwrap()
            .unwrap();
        assert_eq!(
            observed.state,
            if effect == FaultEffect::CrashBefore {
                ArchiveState::Starting
            } else {
                ArchiveState::Active
            }
        );
        Store::activate_archive(store.archive_control(), &confirmed).unwrap();
        append(&store, 3);
        let status = step(&mut dst, &store, 2).unwrap();
        assert_eq!(
            Store::activate_archive(store.archive_control(), &confirmed).unwrap(),
            status
        );
        assert_eq!(status.acknowledged.unwrap().through(), 2);
    }
}

#[test]
fn archive_abort_without_custody_preserves_the_gap() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    start(&store, &mut archive(&RamDisk::new()), 1 << 20);
    drop(store);
    disk.crash();
    let (store, _) = open_ram(&disk, config(1));
    let status = store
        .end_archive([8; 32], ArchiveEnd::BreakCoverage)
        .unwrap();
    assert_eq!(
        (status.state, status.acknowledged, status.held_bytes),
        (ArchiveState::Broken, None, 0)
    );
    drop(store);
    disk.crash();
    let (store, _) = open_ram(&disk, config(1));
    assert_eq!(
        Store::archive_status(store.archive_control()).unwrap(),
        Some(status)
    );
    append(&store, 1);
    store.checkpoint(&[], store.last_lsn()).unwrap();
}

#[test]
fn archive_reservation_publishes_only_once_while_held() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    let mut held = store
        .prepare_archive(plan(1 << 20), cut().lineage, cut().release)
        .unwrap();
    held.publish_held(&[]).unwrap();
    assert_eq!(held.publish_held(&[]), Err(Error::ArchiveState));
    drop(held);
    assert!(store.archive_holding());
    assert_eq!(
        Store::archive_status(store.archive_control())
            .unwrap()
            .unwrap()
            .state,
        ArchiveState::Starting
    );
}

#[test]
fn audit_requires_a_known_base_tag_before_the_first_object() {
    let mut bank =
        include_bytes!("../../../../worth-query-host/tests/suite/bank_world/audit.bin").to_vec();
    let read = |mut bytes: &[u8]| worth_store::AuditPackage::read(&mut bytes, Default::default());
    assert!(read(&bank).is_ok());
    // WRTEXAM1 header and object count are followed by the base tag.
    assert_eq!(bank[20], 1);
    for invalid in [2, 255] {
        bank[20] = invalid;
        assert!(matches!(read(&bank), Err(Error::Corrupt { .. })));
    }
}
