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
    store.activate_archive(&base).unwrap();
    append(&store, 3);
    let initial = store.archive_status().unwrap().unwrap();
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
        assert_eq!(store.archive_status().unwrap(), Some(initial));
    }
}

#[test]
fn missing_or_damaged_intervals_never_yield_shorter_coverage() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    let sink = RamDisk::new();
    let mut dst = archive(&sink);
    let base = start(&store, &mut dst, 1 << 20);
    store.activate_archive(&base).unwrap();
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
        let mut ack = store.activate_archive(&base).unwrap().acknowledged.unwrap();
        let mut expected = vec![ack.prefix_digest()];
        let stream = worth_id::AuditStream::new(base.cut.home, base.cut.lineage, base.cut.release);
        append(&store, 17);
        for record in store.read_durable_range(2, 19).unwrap().records().unwrap() {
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
        store.activate_archive(&base).unwrap();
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
        let saved = store
            .archive_status()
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
    store.activate_archive(&base).unwrap();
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
                store.read_durable_range(2, 3),
                Err(Error::OutsideCoverage)
            ));
        }
        assert_eq!(sink.contents(&name).unwrap(), forged);
        assert_eq!(
            store
                .activate_archive(&base)
                .unwrap()
                .acknowledged
                .unwrap()
                .through(),
            0
        );
    }
}

#[test]
fn archive_cursor_admits_exact_kernel_maximum_and_rejects_overflow() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    let mut payload = vec![0x81; 16 << 20];
    let _ = store
        .commit(&payload, Durability::StrictFullSync, ())
        .unwrap();
    let loan = store.read_durable_range(0, 1).unwrap();
    assert_eq!(loan.records().unwrap()[0].payload(), payload);
    payload.push(0);
    assert!(matches!(
        store.commit(&payload, Durability::MemoryOnly, ()),
        Err(Error::TooLarge { .. })
    ));
    assert!(matches!(
        store.read_durable_range(0, u64::MAX),
        Err(Error::OutsideCoverage)
    ));
}

#[test]
fn exported_ranges_reject_a_valid_crc_below_the_last_epoch() {
    let disk = RamDisk::new();
    let mut dst = archive(&RamDisk::new());
    let (store, _) = open_ram(&disk, config(1));
    let base = start(&store, &mut dst, 1 << 20);
    store.activate_archive(&base).unwrap();
    drop(store);
    let (store, _) = open_ram(&disk, config(1));
    assert!(store.epoch().get() > 1);
    append(&store, 2);
    let first = step(&mut dst, &store, 1).unwrap().acknowledged.unwrap();
    let media = RamMedia::new(&disk);
    let (path, mut bytes) = media
        .list("wal")
        .unwrap()
        .into_iter()
        .find_map(|file| {
            let path = format!("wal/{file}");
            let bytes = disk.contents(&path)?;
            (bytes.len() >= 40 + 1224 && bytes.ends_with(&[1; 1200])).then_some((path, bytes))
        })
        .unwrap();
    let start = bytes.len() - 1224;
    let frame = bytes.get_mut(start..).unwrap();
    frame
        .get_mut(16..20)
        .unwrap()
        .copy_from_slice(&1u32.to_le_bytes());
    let crc = worth_store::crc32c(frame.get(8..).unwrap());
    frame
        .get_mut(4..8)
        .unwrap()
        .copy_from_slice(&crc.to_le_bytes());
    assert!(disk.corrupt(&path, start, frame));
    assert!(step(&mut dst, &store, 1).is_err());
    assert_eq!(
        store.archive_status().unwrap().unwrap().acknowledged,
        Some(first)
    );
}

#[test]
fn selected_frames_are_private_and_impossible_lengths_fail_before_allocation() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    let sink = RamDisk::new();
    let mut dst = archive(&sink);
    let base = start(&store, &mut dst, 1 << 20);
    store.activate_archive(&base).unwrap();
    append(&store, 3);
    let tip = step(&mut dst, &store, 3).unwrap().acknowledged.unwrap();
    let limits = RecoveryLimits::default();
    let chain = dst.verify_chain(tip, limits).unwrap();
    let name = object(&sink, "-frames");
    RamMedia::new(&sink)
        .write_at(&name, 1232, &u64::MAX.to_le_bytes())
        .unwrap();
    assert!(matches!(
        dst.verify_chain(tip, limits),
        Err(Error::ArchiveDiverged)
    ));
    let mut records = chain.selected(chain.point(2).unwrap()).unwrap();
    assert_eq!(records.next().unwrap().unwrap().payload(), vec![0; 1200]);
    assert_eq!(records.next().unwrap().unwrap().payload(), vec![1; 1200]);
    assert!(records.next().is_none());
}

#[test]
fn a_late_frame_error_stops_streaming_without_advancing_the_receipt() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let sink = RamDisk::new();
    let mut dst = archive(&sink);
    let base = start(&store, &mut dst, 8 << 20);
    let initial = store.activate_archive(&base).unwrap().acknowledged;
    for i in 1..=3 {
        let _ = store
            .commit(&vec![i; 600 << 10], Durability::StrictFullSync, ())
            .unwrap();
    }
    let (path, len) = RamMedia::new(&disk)
        .list("wal")
        .unwrap()
        .into_iter()
        .find_map(|name| {
            let path = format!("wal/{name}");
            let bytes = disk.contents(&path)?;
            (bytes.last() == Some(&3)).then_some((path, bytes.len()))
        })
        .unwrap();
    assert!(disk.corrupt(&path, len - 1, &[4]));
    let mut seen = Vec::new();
    let result = dst.archive_step::<Error>(&store, 3, None, |record| {
        seen.push(record.lsn().get());
        Ok(Default::default())
    });
    assert!(result.is_err());
    assert_eq!(seen, [1, 2]);
    assert_eq!(
        store.archive_status().unwrap().unwrap().acknowledged,
        initial
    );
    let frames = object(&sink, "-frames");
    assert!(RamMedia::new(&sink).stat(&frames).unwrap().unwrap() > 1 << 20);
    // A bad source frame must not hide independent damage to the held base.
    let inventory = object(&sink, "-inventory");
    let original = sink.contents(&inventory).unwrap();
    assert!(sink.corrupt(&inventory, 0, &[original[0] ^ 1]));
    assert!(step(&mut dst, &store, 3).is_err());
    assert_eq!(
        store.archive_status().unwrap().unwrap().state,
        ArchiveState::CoverageLost
    );
    assert!(sink.corrupt(&inventory, 0, &original));
    store.verify_archive(&dst, request().limits).unwrap();
    assert!(disk.corrupt(&path, len - 1, &[3]));
    let tip = step(&mut dst, &store, 3).unwrap().acknowledged.unwrap();
    assert_eq!(
        dst.verify_chain(tip, request().limits)
            .unwrap()
            .records()
            .len(),
        3
    );
}
