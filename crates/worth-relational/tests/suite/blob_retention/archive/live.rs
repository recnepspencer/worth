use super::*;

fn active(home: &Home, dst: &mut BackupArchive, cap: u64) {
    let base = home.start_archive(dst, plan(cap), [3; 32]).unwrap();
    home.store().activate_archive(&base).unwrap();
}

#[test]
fn damaged_unarchived_attachment_still_allows_operator_abort() {
    let disk = RamDisk::new();
    let home = open(&disk, schema(), &clock());
    let mut dst = archive(&RamDisk::new());
    active(&home, &mut dst, 1 << 20);
    let bytes = b"transient upload before power loss";
    let id = home.store().blobs().put(bytes).unwrap();
    insert_blob(&home, MAIN, id);
    drop(home);
    disk.crash();
    let (name, offset) = RamMedia::new(&disk)
        .list("blobs/segments")
        .unwrap()
        .into_iter()
        .find_map(|file| {
            let path = format!("blobs/segments/{file}");
            disk.contents(&path)?
                .windows(bytes.len())
                .position(|w| w == bytes)
                .map(|i| (path, i))
        })
        .unwrap();
    assert!(disk.corrupt(&name, offset, b"!"));
    let home = open(&disk, schema(), &clock());
    let status = home.store().archive_status().unwrap().unwrap();
    assert_ne!(status.state, ArchiveState::Active);
    assert!(status.held_bytes > 0);
    assert!(home.archive_step(&mut dst, 16).is_err());
    assert!(home.checkpoint().is_err());
    home.end_archive([4; 32], ArchiveEnd::BreakCoverage)
        .unwrap();
}

#[test]
fn tags_charge_only_uncovered_objects() {
    for base in [true, false] {
        let home = open(&RamDisk::new(), schema(), &clock());
        let mut dst = archive(&RamDisk::new());
        let size = if base { 3 << 20 } else { 1 << 20 };
        if !base {
            active(&home, &mut dst, 2 << 20);
        }
        let blob = home.store().blobs().put(&vec![9; size]).unwrap();
        let (_, commit) = insert_blob(&home, MAIN, blob);
        if base {
            active(&home, &mut dst, 2 << 20);
        } else {
            home.archive_step(&mut dst, 1).unwrap();
        }
        home.tag_frontier_expected(principal(8), None, commit)
            .unwrap();
        assert!(home.store().archive_status().unwrap().unwrap().held_bytes < 8192);
        let tip = home
            .archive_step(&mut dst, 1)
            .unwrap()
            .acknowledged
            .unwrap();
        let limits = RecoveryLimits::default();
        let chain = dst.verify_chain(tip, limits).unwrap();
        assert!(chain.ranges().last().unwrap().unwrap().1.is_empty());
        let point = chain.point(tip.through()).unwrap();
        assert_eq!(
            inspect_prefix(
                &chain,
                point,
                point.home(),
                ([2; 32], [3; 32]),
                &schema(),
                limits
            )
            .unwrap()
            .tags,
            1
        );
    }
}

#[test]
fn collected_commit_cannot_be_tagged() {
    let home = open(&RamDisk::new(), schema(), &clock());
    let branch = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
        .unwrap();
    let blob = home.store().blobs().put(b"gone").unwrap();
    let (_, commit) = insert_blob(&home, branch, blob);
    home.delete_branch::<Error>(branch, None, |_| Ok(()))
        .unwrap();
    assert_eq!(sweep(&home), 1);
    assert!(home
        .tag_frontier_expected(principal(8), None, commit)
        .is_err());
}

#[test]
fn staging_consumes_capacity_before_flush() {
    let home = open(&RamDisk::new(), schema(), &clock());
    let mut dst = archive(&RamDisk::new());
    active(&home, &mut dst, 2 << 20);
    let held = || home.store().archive_status().unwrap().unwrap().held_bytes;
    let before = held();
    let mut w = home.stage_blob().unwrap();
    w.push(&vec![1; 1 << 20]).unwrap();
    assert_eq!(held(), before + (1 << 20));
    assert!(w.push(&vec![2; 1 << 20]).is_err());
    w.abort().unwrap();
    assert_eq!(held(), before);
}

#[test]
fn broken_ids_stay_spent_across_restart() {
    let disk = RamDisk::new();
    let mut dst = archive(&RamDisk::new());
    for (attempt, id) in [(5, 4), (6, 7), (8, 4)] {
        let home = open(&disk, schema(), &clock());
        let mut p = plan(1 << 20);
        p.archive_id = [id; 32];
        p.request.attempt = [attempt; 32];
        let result = home.start_archive(&mut dst, p, [3; 32]);
        if attempt == 8 {
            assert!(result.is_err());
            return;
        }
        result.unwrap();
        home.end_archive(p.archive_id, ArchiveEnd::BreakCoverage)
            .unwrap();
    }
}

#[test]
fn acknowledged_range_loss_stops_export() {
    let disk = RamDisk::new();
    let home = open(&disk, schema(), &clock());
    let sink = RamDisk::new();
    let mut dst = archive(&sink);
    active(&home, &mut dst, 1 << 20);
    let media = RamMedia::new(&sink);
    let mut receipts = Vec::new();
    let mut files = BTreeSet::new();
    let mut middle = String::new();
    for i in 1..=3 {
        home.act(MAIN, |tx| tx.put_record(principal(3), vec![Value::UInt(i)]))
            .unwrap();
        receipts.push(
            home.archive_step(&mut dst, 1)
                .unwrap()
                .acknowledged
                .unwrap(),
        );
        for name in media.list("").unwrap() {
            if name.ends_with("-frames") && files.insert(name.clone()) && i == 2 {
                middle = name;
            }
        }
    }
    let bytes = sink.contents(&middle).unwrap();
    media.remove(&middle).unwrap();
    drop(home);
    let home = open(&disk, schema(), &clock());
    home.act(MAIN, |tx| tx.put_record(principal(3), vec![Value::UInt(4)]))
        .unwrap();
    let tip = *receipts.last().unwrap();
    let limits = RecoveryLimits::default();
    assert!(
        matches!(dst.availability(tip,limits),worth_store::ArchiveCoverage::Damaged{last_verified,..} if last_verified.as_ref()==receipts.first())
    );
    assert!(dst.verify_chain(tip, limits).is_err());
    assert!(home.archive_step(&mut dst, 1).is_err());
    let status = home.store().archive_status().unwrap().unwrap();
    assert_eq!(status.state, ArchiveState::CoverageLost);
    assert_eq!(
        status.verified_through,
        receipts.first().map(|p| p.through())
    );
    assert!(home.checkpoint().is_err());
    media.write_at(&middle, 0, &bytes).unwrap();
    assert_eq!(
        home.store().verify_archive(&dst, limits).unwrap().state,
        ArchiveState::Active
    );
}

#[test]
fn checkpoints_progress_under_four_writers() {
    let home = open(&RamDisk::new(), schema(), &clock());
    exercise_turnover(home, archive(&RamDisk::new()), 400);
}

#[test]
fn directory_turnover_under_four_writers() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .canonicalize()
        .unwrap()
        .join(format!("turnover-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let (home, _) = Home::open(
        worth_store::FsMedia::open(root.join("home")).unwrap(),
        schema(),
        config(&clock()),
    )
    .unwrap();
    // Exercise real namespace flushes in every build. The release run uses
    // the same 1,600-write pressure workload as the in-memory run.
    let rounds = if cfg!(debug_assertions) { 16 } else { 400 };
    exercise_turnover(
        home,
        BackupArchive::create(root.join("vault")).unwrap(),
        rounds,
    );
    std::fs::remove_dir_all(root).unwrap();
}

fn exercise_turnover(home: Home, mut dst: BackupArchive, rounds: u64) {
    active(&home, &mut dst, 128 << 10);
    let refused = std::sync::atomic::AtomicUsize::new(0);
    let checkpoints = std::thread::scope(|scope| {
        let mut writers = Vec::new();
        for n in 1..=4 {
            let (home, refused) = (&home, &refused);
            writers.push(scope.spawn(move || {
                for i in 0..rounds {
                    let mut tx = home.begin(MAIN, None).unwrap();
                    tx.put_record(principal(n), vec![Value::UInt(i)]).unwrap();
                    match home.commit(tx) {
                        worth_relational::CommitOutcome::Committed(_) => (),
                        worth_relational::CommitOutcome::ProvenNoEffect(Error::Store(
                            worth_store::Error::ArchivePressure,
                        )) => {
                            refused.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        }
                        other => panic!("unexpected write outcome {other:?}"),
                    }
                }
            }));
        }
        let mut checkpoints = 0;
        while writers.iter().any(|writer| !writer.is_finished()) || checkpoints < 32 {
            home.archive_checkpoint(&mut dst).unwrap();
            checkpoints += 1;
        }
        checkpoints
    });
    let tip = home.archive_checkpoint(&mut dst).unwrap();
    let failed = u64::try_from(refused.into_inner()).unwrap();
    let attempts = 4 * rounds;
    assert_eq!(tip, 1 + attempts - failed);
    assert!(
        tip > attempts.min(512),
        "checkpoints={checkpoints} refused={failed}/{attempts}"
    );
    home.reclaim_with_archive(ReclaimLimits::UNBOUNDED, Some(&mut dst))
        .unwrap();
}

#[test]
fn rotation_preserves_both_sides_of_a_busy_cut_across_double_crash() {
    let disk = RamDisk::new();
    let sink = RamDisk::new();
    let mut dst = archive(&sink);
    let home = open(&disk, schema(), &clock());
    active(&home, &mut dst, 1 << 20);
    let write = |h: &Home, i| {
        h.act(MAIN, |tx| tx.put_record(principal(3), vec![Value::UInt(i)]))
            .unwrap()
    };
    write(&home, 1);
    let mut request = plan(1 << 20).request;
    request.attempt = [21; 32];
    let (old, new) = home.rotate_archive(&mut dst, request, [3; 32]).unwrap();
    assert_eq!(old.through(), new.cut.through);
    let status = home.store().archive_status().unwrap().unwrap();
    assert_eq!(status.last_drill, Some(old.through()));
    let base = status.acknowledged.unwrap();
    assert_eq!(base.prefix_digest(), old.prefix_digest());
    assert_eq!(base.base(), new.id);
    drop(home);
    for _ in 0..2 {
        disk.crash();
        drop(open(&disk, schema(), &clock()));
    }
    let home = open(&disk, schema(), &clock());
    write(&home, 2);
    let tip = home
        .archive_step(&mut dst, 16)
        .unwrap()
        .acknowledged
        .unwrap();
    assert_eq!(tip.base(), new.id);
    assert!(tip.through() > base.through());
    for end in [old, tip] {
        let chain = dst.verify_chain(end, request.limits).unwrap();
        assert_eq!(
            chain.point(old.through()).unwrap().prefix_digest(),
            old.prefix_digest()
        );
    }
}
