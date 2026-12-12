use super::*;
use worth_relational::CommitOutcome;
use worth_store::Error as Storage;

fn write(home: &Home, value: u64) -> CommitOutcome {
    let mut tx = home.begin(MAIN, None).unwrap();
    tx.put_record(principal(17), vec![Value::UInt(value)])
        .unwrap();
    home.commit(tx)
}

fn reopen(home: Home, disk: &RamDisk, iteration: usize) -> Home {
    drop(home);
    disk.crash();
    Home::open(RamMedia::new(disk), schema(), config(&clock()))
        .unwrap_or_else(|error| panic!("reopen {iteration} failed: {error:?}"))
        .0
}

fn drain(home: &Home, dst: &mut BackupArchive) {
    let last = home.store().last_lsn().get();
    let mut through = home
        .store()
        .archive_status()
        .unwrap()
        .unwrap()
        .acknowledged
        .unwrap()
        .through();
    while through < last {
        let next = home.archive_step(dst, 16).unwrap().acknowledged.unwrap();
        assert!(next.through() > through);
        through = next.through();
    }
    assert_eq!(through, last);
}

#[test]
fn archive_pressure_allows_45_reopens_then_drain_and_normal_writes() {
    const CAP: u64 = 8192;
    for starting in [false, true] {
        let disk = RamDisk::new();
        let mut home = open(&disk, schema(), &clock());
        let mut dst = archive(&RamDisk::new());
        let base = home.start_archive(&mut dst, plan(CAP), [3; 32]).unwrap();
        if !starting {
            home.store().activate_archive(&base).unwrap();
        }
        let mut last = 0;
        for n in 1..=CAP {
            match write(&home, n) {
                CommitOutcome::Committed(_) => last = n,
                CommitOutcome::ProvenNoEffect(Error::Store(Storage::ArchivePressure)) => break,
                other => panic!("unexpected write outcome {other:?}"),
            }
        }
        assert!((1..CAP).contains(&last));
        let tip = home.store().last_lsn().get();
        let mut held = home.store().archive_status().unwrap().unwrap().held_bytes;
        for i in 1..=45 {
            home = reopen(home, &disk, i);
            let status = home.store().archive_status().unwrap().unwrap();
            assert!(status.held_bytes > held);
            held = status.held_bytes;
            assert_eq!(status.acknowledged.is_none(), starting);
        }
        assert!(held > CAP);
        assert!(matches!(
            write(&home, last + 1),
            CommitOutcome::ProvenNoEffect(Error::Store(Storage::ArchivePressure))
        ));
        assert_eq!(home.store().last_lsn().get(), tip + 45);
        assert_eq!(
            home.begin(MAIN, None)
                .unwrap()
                .record(principal(17))
                .unwrap(),
            Some(vec![Value::UInt(last)])
        );
        assert!(matches!(
            home.checkpoint(),
            Err(Error::Store(Storage::ArchiveBehind))
        ));
        if starting {
            home.store().activate_archive(&base).unwrap();
        }
        drain(&home, &mut dst);
        assert_eq!(home.checkpoint().unwrap(), tip + 45);
        assert!(write(&home, last + 1).is_committed());
        home.archive_step(&mut dst, 1).unwrap();
        home.end_archive([4; 32], ArchiveEnd::Drain).unwrap();
    }
}

#[test]
fn archive_reopen_bounds_an_acknowledged_incarnation_run() {
    let disk = RamDisk::new();
    let mut home = open(&disk, schema(), &clock());
    let mut dst = archive(&RamDisk::new());
    let base = home
        .start_archive(&mut dst, plan(1 << 20), [3; 32])
        .unwrap();
    home.store().activate_archive(&base).unwrap();
    // An unarchived user record requires recovery on every restart.
    assert!(write(&home, 1).is_committed());
    for i in 1..=129 {
        home = reopen(home, &disk, i);
    }
    // A lagging archive still fences the automatic checkpoint at open.
    let last = home.store().last_lsn().get();
    assert_eq!(last, base.cut.through + 130);
    drain(&home, &mut dst);
    home = reopen(home, &disk, 130);
    assert_eq!(home.store().last_lsn().get(), last + 1);
    drop(home);
    disk.crash();
    let (_, report) = Home::open(RamMedia::new(&disk), schema(), config(&clock())).unwrap();
    assert_eq!(report.replayed, 1);
}

#[test]
fn archive_close_can_discard_a_speculative_branch_above_the_cap() {
    let disk = RamDisk::new();
    let mut home = open(&disk, schema(), &clock());
    let mut dst = archive(&RamDisk::new());
    let plan = plan(5000);
    let base = home.start_archive(&mut dst, plan, [3; 32]).unwrap();
    home.store().activate_archive(&base).unwrap();
    let branch = home
        .fork(MAIN, DurabilityPolicy::MemoryOnly, no_note)
        .unwrap();
    // Make the volatile fork durable before the crash sequence.
    assert!(write(&home, 1).is_committed());
    for i in 1..=45 {
        home = reopen(home, &disk, i);
    }
    let before = home.store().archive_status().unwrap().unwrap().held_bytes;
    assert!(before > plan.hold_bytes_cap);
    assert!(home.branch(branch).is_ok());
    assert!(matches!(
        home.close(no_record),
        Err(Error::Store(Storage::ArchiveBehind))
    ));
    assert!(home.branch(branch).is_err());
    assert!(home.store().archive_status().unwrap().unwrap().held_bytes > before);
    drain(&home, &mut dst);
    home.close(no_record).unwrap();
}

#[test]
fn a_refused_archive_start_or_full_hold_cannot_activate_a_clean_writer() {
    let disk = RamDisk::new();
    open(&disk, schema(), &clock()).close(no_record).unwrap();
    let mut dst = archive(&RamDisk::new());
    let home = open(&disk, schema(), &clock());
    for invalid in [
        plan(1),
        ArchivePlan {
            max_frames_per_range: 0,
            ..plan(8192)
        },
    ] {
        assert!(home.start_archive(&mut dst, invalid, [3; 32]).is_err());
        assert!(!home.store().epoch_reserved());
    }
    // Enough capacity for a frame header, too little for this first batch.
    let base = home.start_archive(&mut dst, plan(4300), [3; 32]).unwrap();
    home.store().activate_archive(&base).unwrap();
    home.close(no_record).unwrap();
    drop(home);
    let home = open(&disk, schema(), &clock());
    assert!(!home.store().epoch_reserved());
    assert!(matches!(
        write(&home, 1),
        CommitOutcome::ProvenNoEffect(Error::Store(Storage::ArchivePressure))
    ));
    assert!(!home.store().epoch_reserved());
    let m = home.store().media_counters();
    assert_eq!((m.writes, m.syncs(), m.atomic_replaces), (0, 0, 0));
}

#[test]
fn an_archive_must_fit_both_activation_and_upload_custody_before_issuing_a_lease() {
    for cap in [4300, 8192] {
        let disk = RamDisk::new();
        let home = open(&disk, schema(), &clock());
        let mut dst = archive(&RamDisk::new());
        let base = home.start_archive(&mut dst, plan(cap), [3; 32]).unwrap();
        home.store().activate_archive(&base).unwrap();
        home.close(no_record).unwrap();
        drop(home);
        let home = open(&disk, schema(), &clock());
        let before = home.store().last_lsn();
        let upload = home.begin_upload(principal(8));
        if cap == 4300 {
            assert!(matches!(
                upload,
                Err(Error::Store(Storage::ArchivePressure))
            ));
            assert_eq!(home.store().last_lsn(), before);
            assert!(!home.store().epoch_reserved());
            assert_eq!(home.store().blobs().open_leases(), 0);
            home.close(no_record).unwrap();
            let m = home.store().media_counters();
            assert_eq!((m.writes, m.syncs(), m.atomic_replaces), (0, 0, 0));
        } else {
            let mut upload = upload.unwrap();
            assert_eq!(home.store().durable_lsn(), before.get() + 2);
            upload.push(b"data").unwrap();
            upload.commit().unwrap();
        }
    }
}
