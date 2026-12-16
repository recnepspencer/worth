use super::*;

fn object(disk: &RamDisk, suffix: &str) -> String {
    RamMedia::new(disk)
        .list("")
        .unwrap()
        .into_iter()
        .find(|name| name.ends_with(suffix))
        .unwrap()
}

#[test]
fn orphan_parts_are_rebuilt_only_without_a_descriptor() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    let sink = RamDisk::new();
    let base = start(&store, &mut archive(&sink), 1 << 20);
    Store::activate_archive(store.archive_control(), &base).unwrap();
    append(&store, 3);
    let initial = Store::archive_status(store.archive_control())
        .unwrap()
        .unwrap();
    for lost in [true, false] {
        assert!(step(
            &mut uncertain(&sink, DirectoryMode::ExistingOnly),
            &store,
            3
        )
        .is_err());
        if lost {
            sink.crash();
        }
        let media = RamMedia::new(&sink);
        let frames = object(&sink, "-frames");
        assert_eq!(media.stat(&frames).unwrap(), Some(3 * 1232));
        media.truncate(&frames, 12).unwrap();
        if !lost {
            assert_eq!(
                step(&mut reopen(&sink), &store, 3),
                Err(Error::ArchiveDiverged)
            );
            assert_eq!(media.stat(&frames).unwrap(), Some(12));
        }
        assert_eq!(
            Store::archive_status(store.archive_control()).unwrap(),
            Some(initial)
        );
    }
}

#[test]
fn missing_or_damaged_intervals_never_yield_shorter_coverage() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    let sink = RamDisk::new();
    let mut dst = archive(&sink);
    let base = start(&store, &mut dst, 1 << 20);
    Store::activate_archive(store.archive_control(), &base).unwrap();
    append(&store, 5);
    let first = step(&mut dst, &store, 3).unwrap().acknowledged.unwrap();
    let frames = object(&sink, "-frames");
    let descriptor = object(&sink, "-range");
    let tip = step(&mut dst, &store, 8).unwrap().acknowledged.unwrap();
    let limits = RecoveryLimits::default();
    let chain = dst.verify_chain(tip, limits).unwrap();
    assert_eq!(
        chain.point(3).unwrap().prefix_digest(),
        first.prefix_digest()
    );
    assert!(dst
        .verify_chain(
            tip,
            RecoveryLimits {
                max_entries: 4,
                ..limits
            }
        )
        .is_err());
    let mut altered = tip.to_bytes();
    altered[104] ^= 1;
    let altered = worth_store::RangeReceipt::from_bytes(&altered).unwrap();
    assert!(dst.verify_chain(altered, limits).is_err());
    let media = RamMedia::new(&sink);
    let body = sink.contents(&frames).unwrap();
    media.truncate(&frames, 1232).unwrap();
    for cut in [first, tip] {
        assert!(dst.verify_chain(cut, limits).is_err());
    }
    media.write_at(&frames, 0, &body).unwrap();
    assert!(dst.verify_chain(tip, limits).is_ok());
    media.remove(&descriptor).unwrap();
    assert!(matches!(
        dst.verify_chain(tip, limits),
        Err(Error::OutsideCoverage)
    ));
}

#[test]
fn archive_partitions_preserve_the_same_prefix_across_rolls_and_recovery() {
    for seed in 1..=64u64 {
        let source = RamDisk::new();
        let sink = RamDisk::new();
        let mut dst = archive(&sink);
        let config = config(1).with_segment_bytes(4096);
        let (store, _) = open_ram(&source, config.clone());
        append(&store, 2);
        let base = start(&store, &mut dst, 1 << 20);
        let mut ack = Store::activate_archive(store.archive_control(), &base)
            .unwrap()
            .acknowledged
            .unwrap();
        let mut expected = vec![ack.prefix_digest()];
        let stream = worth_id::AuditStream::new(base.cut.home, base.cut.lineage, base.cut.release);
        append(&store, 17);
        for record in store
            .covered_range(u64::MAX)
            .unwrap()
            .read(2, 19)
            .unwrap()
            .records()
            .unwrap()
        {
            expected.push(stream.link(
                *expected.last().unwrap(),
                record.stamp(),
                1,
                record.payload(),
            ));
        }
        let first = step(&mut dst, &store, seed % 7 + 1)
            .unwrap()
            .acknowledged
            .unwrap();
        store
            .checkpoint(&[], worth_store::Lsn::new(first.through()))
            .unwrap();
        drop(store);
        source.crash();
        let (store, _) = open_ram(&source, config);
        ack = first;
        while ack.through() < 19 {
            let limit = (seed * ack.through()) % 11 + 1;
            let next = step(&mut dst, &store, limit).unwrap().acknowledged.unwrap();
            assert_eq!(next.through(), (ack.through() + limit).min(19));
            ack = next;
        }
        let chain = dst.verify_chain(ack, RecoveryLimits::default()).unwrap();
        for (lsn, digest) in (2..).zip(expected) {
            assert_eq!(
                chain.point(lsn).unwrap().prefix_digest(),
                digest,
                "seed {seed}"
            );
        }
    }
}

#[test]
fn manifest_acknowledgment_crash_advances_exactly_once() {
    for effect in [FaultEffect::CrashBefore, FaultEffect::CrashAfter] {
        let source = RamDisk::new();
        let sink = RamDisk::new();
        let mut dst = archive(&sink);
        let (store, _) = open_ram(&source, config(1));
        let base = start(&store, &mut dst, 1 << 20);
        Store::activate_archive(store.archive_control(), &base).unwrap();
        append(&store, 5);
        drop(store);
        let faults = FaultPlan::crash_at(MediaOp::AtomicReplace, 2, effect);
        let (store, _) = Store::open(RamMedia::with_faults(&source, faults), config(1)).unwrap();
        assert!(step(&mut dst, &store, 3).is_err());
        assert!(store.checkpoint(&[], worth_store::Lsn::new(3)).is_err());
        drop(store);
        drop(dst);
        sink.crash();
        let mut dst = reopen(&sink);
        let (store, _) = open_ram(&source, config(1));
        let saved = Store::archive_status(store.archive_control())
            .unwrap()
            .unwrap()
            .acknowledged
            .unwrap();
        if effect == FaultEffect::CrashBefore {
            assert_eq!(saved.through(), 0);
            assert_eq!(
                step(&mut dst, &store, 2),
                Err(Error::ArchiveLimit { required: 3 })
            );
            assert_eq!(
                step(&mut dst, &store, 5)
                    .unwrap()
                    .acknowledged
                    .unwrap()
                    .through(),
                3
            );
        } else {
            assert_eq!(saved.through(), 3);
        }
        let tip = step(&mut dst, &store, 5).unwrap().acknowledged.unwrap();
        assert_eq!(tip.through(), 5);
        store.checkpoint(&[], store.last_lsn()).unwrap();
        let chain = dst.verify_chain(tip, RecoveryLimits::default()).unwrap();
        assert_eq!(chain.ranges().count(), 2);
        assert_eq!(chain.records().len(), 5);
    }
}

#[test]
fn surviving_successor_cannot_borrow_an_end_from_an_unflushed_tail() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    let sink = RamDisk::new();
    let base = start(&store, &mut archive(&sink), 1 << 20);
    Store::activate_archive(store.archive_control(), &base).unwrap();
    append(&store, 2);
    assert!(step(
        &mut uncertain(&sink, DirectoryMode::ExistingOnly),
        &store,
        2
    )
    .is_err());
    let name = object(&sink, "-range");
    // Change through and count together. Neither an end beyond assignment
    // nor an assigned but unflushed end may dictate a retry limit.
    for end in [3u64, u64::MAX] {
        assert!(sink.corrupt(&name, 196, &end.to_le_bytes()));
        assert!(sink.corrupt(&name, 236, &end.to_le_bytes()));
        let forged = sink.contents(&name).unwrap();
        let mut dst = reopen(&sink);
        assert_eq!(step(&mut dst, &store, 1), Err(Error::ArchiveDiverged));
        if end == 3 {
            let _ = store
                .commit(b"unflushed", Durability::MemoryOnly, ())
                .unwrap();
            assert_eq!(step(&mut dst, &store, 1), Err(Error::ArchiveDiverged));
            assert!(matches!(
                store.covered_range(u64::MAX).unwrap().read(2, 3),
                Err(Error::OutsideCoverage)
            ));
        }
        assert_eq!(sink.contents(&name).unwrap(), forged);
        assert_eq!(
            Store::activate_archive(store.archive_control(), &base)
                .unwrap()
                .acknowledged
                .unwrap()
                .through(),
            0
        );
    }
}

#[test]
fn archive_cursor_reads_records_on_both_sides_of_the_frame_ceiling() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    let single = vec![0x81; 16 << 20];
    let mut chunked = single.clone();
    chunked.push(0);
    for payload in [&single, &chunked] {
        let _ = store
            .commit(payload, Durability::StrictFullSync, ())
            .unwrap();
    }
    let loan = store.covered_range(u64::MAX).unwrap().read(0, 2).unwrap();
    let records = loan.records().unwrap();
    assert_eq!(records[0].payload(), single);
    assert_eq!(records[1].payload(), chunked);
    assert!(matches!(
        store.covered_range(u64::MAX).unwrap().read(0, u64::MAX),
        Err(Error::OutsideCoverage)
    ));
}

#[test]
fn coverage_caps_fresh_ranges_retries_and_bases_without_releasing_holds() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    let sink = RamDisk::new();
    let base = start(&store, &mut archive(&sink), 1 << 20);
    Store::activate_archive(store.archive_control(), &base).unwrap();
    let frozen = store.covered_range(u64::MAX).unwrap();
    let _ = store
        .commit(b"pending", Durability::MemoryOnly, ())
        .unwrap();
    let before = store.media_counters();
    let held = Store::archive_status(store.archive_control())
        .unwrap()
        .unwrap();
    assert_eq!(step(&mut reopen(&sink), &store, 1).unwrap(), held);
    assert_eq!(store.media_counters().since(&before).full_syncs, 0);
    append(&store, 1);
    let shown = store.covered_range(0).unwrap();
    let status = Store::archive_status(store.archive_control())
        .unwrap()
        .unwrap();
    for cap in [&frozen, &shown] {
        assert_eq!(cap.through(), 0);
        assert!(matches!(cap.read(0, 1), Err(Error::OutsideCoverage)));
        assert_eq!(
            reopen(&sink).archive_step(cap, 2, |_| Err(Error::Exhausted)),
            Ok(status)
        );
        let mut dst = archive(&RamDisk::new());
        let mut parts = dst.begin(request()).unwrap();
        let root = parts.page(b"unshown", &[]).unwrap();
        assert!(matches!(
            parts.finish(
                cap,
                BackupCut {
                    through: 1,
                    ..cut()
                },
                root
            ),
            Err(Error::OutsideCoverage)
        ));
        assert_eq!(dst.discover(ATTEMPT).unwrap(), None);
    }
    assert!(step(
        &mut uncertain(&sink, DirectoryMode::ExistingOnly),
        &store,
        2
    )
    .is_err());
    let name = object(&sink, "-range");
    let uploaded = sink.contents(&name);
    for cap in [&frozen, &shown] {
        assert_eq!(
            reopen(&sink).archive_step(cap, 2, |_| Err(Error::Exhausted)),
            Err(Error::ArchiveDiverged)
        );
        assert_eq!(sink.contents(&name), uploaded);
        assert_eq!(
            Store::archive_status(store.archive_control()).unwrap(),
            Some(status)
        );
        assert!(matches!(
            store.checkpoint(&[], store.last_lsn()),
            Err(Error::ArchiveBehind)
        ));
    }
    assert_eq!(
        step(&mut reopen(&sink), &store, 2)
            .unwrap()
            .acknowledged
            .unwrap()
            .through(),
        2
    );
}

#[test]
fn broken_predecessor_or_enrollment_change_prevents_descriptor_publication() {
    for damaged in [true, false] {
        let (store, _) = open_ram(&RamDisk::new(), config(1));
        let sink = RamDisk::new();
        let mut dst = archive(&sink);
        let base = start(&store, &mut dst, 1 << 20);
        Store::activate_archive(store.archive_control(), &base).unwrap();
        append(&store, 2);
        let before = step(&mut dst, &store, 1).unwrap();
        if damaged {
            assert!(sink.corrupt(&object(&sink, "-frames"), 0, &[0xff]));
            assert!(step(&mut dst, &store, 1).is_err());
            assert_eq!(
                Store::archive_status(store.archive_control()).unwrap(),
                Some(before)
            );
        } else {
            let covered = store.covered_range(2).unwrap();
            assert_eq!(
                dst.archive_step(&covered, 1, |_| {
                    store.end_archive([8; 32], ArchiveEnd::BreakCoverage)?;
                    Ok(Default::default())
                }),
                Err(Error::ArchiveDiverged)
            );
        }
        assert_eq!(
            RamMedia::new(&sink)
                .list("")
                .unwrap()
                .iter()
                .filter(|n| n.ends_with("-range"))
                .count(),
            1
        );
    }
}
