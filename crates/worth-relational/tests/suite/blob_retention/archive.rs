mod reopen;
use super::*;
use worth_relational::inspect_prefix;
use worth_store::{
    ArchiveEnd, ArchivePlan, ArchiveState, BackupArchive, BackupRequest, DirectoryMode, Media,
    RamMedia, RecoveryLimits,
};

fn plan(cap: u64) -> ArchivePlan {
    ArchivePlan {
        archive_id: [4; 32],
        hold_bytes_cap: cap,
        max_frames_per_range: 16,
        request: BackupRequest {
            attempt: [5; 32],
            deployment: [2; 32],
            limits: RecoveryLimits::default(),
        },
    }
}

fn archive(disk: &RamDisk) -> BackupArchive {
    BackupArchive::on_media(Arc::new(RamMedia::new(disk)), DirectoryMode::CreateOnly).unwrap()
}

#[test]
fn partial_archive_acknowledgment_survives_double_crash() {
    let source = RamDisk::new();
    let mut dst = archive(&RamDisk::new());
    let mut home = open(&source, schema(), &clock());
    let base = home
        .start_archive(&mut dst, plan(1 << 20), [3; 32])
        .unwrap();
    let store = home.store();
    store.activate_archive(&base).unwrap();
    let key = principal(4);
    let id = store.blobs().put(b"r").unwrap();
    home.act(MAIN, |tx| tx.put_record(key, vec![reference(id)]))
        .unwrap();
    home.act(MAIN, |tx| tx.delete_record(key)).unwrap();
    let mut states = Vec::new();
    let mut applied = 0;
    for op in ["step", "crash", "crash", "inspect", "step", "inspect"] {
        match op {
            "step" => {
                home.archive_step(&mut dst, 1).unwrap();
            }
            "crash" => {
                drop(home);
                source.crash();
                home = open(&source, schema(), &clock());
            }
            "inspect" => {}
            _ => unreachable!(),
        }
        let tip = home
            .store()
            .archive_status()
            .unwrap()
            .unwrap()
            .acknowledged
            .unwrap();
        let ack = tip.through() - base.cut.through;
        if op == "inspect" {
            let limits = RecoveryLimits::default();
            let chain = dst.verify_chain(tip, limits).unwrap();
            let report = inspect_prefix(
                &chain,
                chain.point(tip.through()).unwrap(),
                base.cut.home,
                ([2; 32], [3; 32]),
                &schema(),
                limits,
            )
            .unwrap();
            applied = report.applied;
            assert_eq!(report.blobs, usize::from(ack == 1));
        }
        states.push(format!(
            r#"    {{ "op": "{op}", "ack": {ack}, "applied": {applied} }}"#
        ));
    }
    let produced = format!(
        "{{\n  \"vars\": [\"s\"],\n  \"states\": [\n    {{}},\n{}\n  ]\n}}\n",
        states.join(",\n")
    );
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../proofs/quint/store/archive.itf.json"
    );
    if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
        std::fs::write(path, &produced).unwrap();
    } else {
        assert_eq!(
            produced,
            include_str!("../../../../../proofs/quint/store/archive.itf.json")
        );
    }
}

#[test]
fn archive_keeps_replaced_content_through_delete_gc_and_restart() {
    let disk = RamDisk::new();
    let sink = RamDisk::new();
    let home = open(&disk, schema(), &clock());
    let bytes = vec![123; 140_000];
    let old = home.store().blobs().put(&bytes).unwrap();
    let mut dst = archive(&sink);
    let base = home
        .start_archive(&mut dst, plan(1 << 20), [3; 32])
        .unwrap();
    home.store().activate_archive(&base).unwrap();
    let branch = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
        .unwrap();
    let (node, _) = insert_blob(&home, branch, old);
    let middle = home.store().last_lsn().get();
    let new = home.store().blobs().put(b"b").unwrap();
    home.act(branch, |tx| tx.put(node, LABEL, vec![reference(new)]))
        .unwrap();
    home.delete_branch::<Error>(branch, None, |_| Ok(()))
        .unwrap();
    drop(home);
    disk.crash();
    let home = open(&disk, schema(), &clock());
    assert!(home.store().archive_status().unwrap().unwrap().held_bytes > 140_000);
    // Even raw collection with an empty final-root set encounters the
    // restored suffix pins before it may reclaim either blob.
    let blobs = home.store().blobs();
    assert_eq!(
        blobs
            .reclaim_within_budget(&[], ReclaimLimits::UNBOUNDED)
            .unwrap()
            .objects_removed,
        0
    );
    assert_eq!(blobs.read_all(old).unwrap(), bytes);
    assert!(matches!(
        home.reclaim_blobs(ReclaimLimits::UNBOUNDED),
        Err(Error::Store(worth_store::Error::ArchiveBehind))
    ));
    let tip = home
        .archive_step(&mut dst, 16)
        .unwrap()
        .acknowledged
        .unwrap();
    assert_eq!(sweep(&home), 2);
    let limits = RecoveryLimits::default();
    let chain = dst.verify_chain(tip, limits).unwrap();
    assert_eq!(chain.blobs().read_all(old).unwrap(), bytes);
    for (lsn, branches, blobs) in [(middle, 2, 1), (tip.through(), 1, 0)] {
        let report = inspect_prefix(
            &chain,
            chain.point(lsn).unwrap(),
            base.cut.home,
            ([2; 32], [3; 32]),
            &schema(),
            limits,
        )
        .unwrap();
        assert_eq!((report.branches, report.blobs), (branches, blobs));
    }
    let media = RamMedia::new(&sink);
    let chunk = media
        .list("")
        .unwrap()
        .into_iter()
        .find(|n| n.contains("-3-") && media.stat(n).unwrap().unwrap() > 1)
        .unwrap();
    media.remove(&chunk).unwrap();
    assert!(dst.verify_chain(tip, limits).is_err());
}

#[test]
fn archive_pressure_before_assignment_preserves_writer_and_close_retry() {
    let home = open(&RamDisk::new(), schema(), &clock());
    let mut dst = archive(&RamDisk::new());
    let base = home.start_archive(&mut dst, plan(8192), [3; 32]).unwrap();
    home.store().activate_archive(&base).unwrap();
    let big = home.store().blobs().put(&vec![1; 8192]).unwrap();
    let mut tx = home.begin(MAIN, None).unwrap();
    let node = tx.create(NODE, 0, SCOPE).unwrap();
    tx.put(
        node,
        LABEL,
        vec![Value::blob(BlobRef::new(
            big.to_bytes(),
            big.to_bytes(),
            8192,
        ))],
    )
    .unwrap();
    assert!(matches!(
        home.commit(tx),
        worth_relational::CommitOutcome::ProvenNoEffect(Error::Store(
            worth_store::Error::ArchivePressure
        ))
    ));
    assert_eq!(home.store().last_lsn().get(), base.cut.through);
    assert_eq!(home.branch(MAIN).unwrap().head(), base.cut.main);
    let small = home.store().blobs().put(b"b").unwrap();
    insert_blob(&home, MAIN, small);
    assert!(matches!(
        home.close(no_record),
        Err(Error::Store(worth_store::Error::ArchiveBehind))
    ));
    let tip = home
        .archive_step(&mut dst, 1)
        .unwrap()
        .acknowledged
        .unwrap();
    assert_eq!(tip.through(), base.cut.through + 1);
    assert_eq!(
        home.end_archive([4; 32], ArchiveEnd::Drain).unwrap().state,
        ArchiveState::Drained
    );
    home.close(no_record).unwrap();
}

#[test]
fn archive_refuses_roll_forward_before_an_incarnation_or_replay() {
    let disk = RamDisk::new();
    let mut dst = archive(&RamDisk::new());
    let release = worth_relational::recovery_release("test", 1, [2; 32]);
    let start = |v| {
        Home::open(
            RamMedia::new(&disk),
            schema(),
            config(&clock()).archive_program("test", v),
        )
    };
    let (home, _) = start(1).unwrap();
    let base = home
        .start_archive(&mut dst, plan(1 << 20), release)
        .unwrap();
    home.store().activate_archive(&base).unwrap();
    home.close(no_record).unwrap();
    drop(home);
    let before = disk.contents("manifest").unwrap();
    assert!(matches!(start(2), Err(Error::Schema(_))));
    assert_eq!(disk.contents("manifest").unwrap(), before);
    let (home, report) = start(1).unwrap();
    assert!(!report.writer_active);
    assert_eq!(home.store().media_counters().write_bytes, 0);
    assert_eq!(home.store().durable_lsn(), base.cut.through);
    home.act(MAIN, |tx| {
        tx.put_record(principal(33), vec![Value::UInt(2)])
    })
    .unwrap();
    let tip = home
        .archive_step(&mut dst, 2)
        .unwrap()
        .acknowledged
        .unwrap();
    assert_eq!(tip.through(), base.cut.through + 2);
    home.end_archive([4; 32], ArchiveEnd::BreakCoverage)
        .unwrap();
    drop(home);
    assert!(start(2).is_ok());
}
