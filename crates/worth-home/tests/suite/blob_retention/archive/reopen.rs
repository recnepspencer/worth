use super::*;
use worth_home::CommitOutcome;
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

/// A clean reopen logs nothing. The checkpoint the lagging archive fences
/// still needs this open's incarnation, logged under maintenance first.
fn incarnate(home: Home) -> Home {
    let tip = home.last_lsn().get();
    assert!(matches!(
        home.checkpoint(),
        Err(Error::Store(Storage::ArchiveBehind))
    ));
    assert_eq!(home.last_lsn().get(), tip + 1);
    home
}

fn drain(home: &Home, dst: &mut BackupArchive) {
    let last = home.last_lsn().get();
    let mut through = worth_store::Store::archive_status(home.archive_control())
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
            worth_store::Store::activate_archive(home.archive_control(), &base).unwrap();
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
        let tip = home.last_lsn().get();
        let mut held = worth_store::Store::archive_status(home.archive_control())
            .unwrap()
            .unwrap()
            .held_bytes;
        for i in 1..=45 {
            home = reopen(home, &disk, i);
            let status = worth_store::Store::archive_status(home.archive_control())
                .unwrap()
                .unwrap();
            assert_eq!(status.held_bytes, held);
            home = incarnate(home);
            let status = worth_store::Store::archive_status(home.archive_control())
                .unwrap()
                .unwrap();
            assert!(status.held_bytes > held);
            held = status.held_bytes;
            assert_eq!(status.acknowledged.is_none(), starting);
        }
        assert!(held > CAP);
        assert!(matches!(
            write(&home, last + 1),
            CommitOutcome::ProvenNoEffect(Error::Store(Storage::ArchivePressure))
        ));
        assert_eq!(home.last_lsn().get(), tip + 45);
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
            worth_store::Store::activate_archive(home.archive_control(), &base).unwrap();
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
    worth_store::Store::activate_archive(home.archive_control(), &base).unwrap();
    for i in 1..=129 {
        home = reopen(home, &disk, i);
        // The 129th open bounds the run itself and logs its own incarnation.
        if i < 129 {
            home = incarnate(home);
        }
    }
    // A lagging archive still fences the automatic checkpoint at open.
    let last = home.last_lsn().get();
    assert_eq!(last, base.cut.through + 129);
    drain(&home, &mut dst);
    home = reopen(home, &disk, 130);
    assert_eq!(home.last_lsn().get(), last + 1);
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
    worth_store::Store::activate_archive(home.archive_control(), &base).unwrap();
    let branch = home
        .fork(MAIN, DurabilityPolicy::MemoryOnly, ForkNote::None)
        .unwrap();
    // Make the volatile fork durable before the crash sequence.
    assert!(write(&home, 1).is_committed());
    for i in 1..=45 {
        home = reopen(home, &disk, i);
    }
    let before = worth_store::Store::archive_status(home.archive_control())
        .unwrap()
        .unwrap()
        .held_bytes;
    assert!(before > plan.hold_bytes_cap);
    assert!(home.branch(branch).is_ok());
    assert!(matches!(
        home.close(),
        Err(Error::Store(Storage::ArchiveBehind))
    ));
    assert!(home.branch(branch).is_err());
    assert!(
        worth_store::Store::archive_status(home.archive_control())
            .unwrap()
            .unwrap()
            .held_bytes
            > before
    );
    drain(&home, &mut dst);
    home.close().unwrap();
}

#[test]
fn speculative_pressure_covers_the_last_accepted_record() {
    let home = open(&RamDisk::new(), schema(), &clock());
    let mut dst = archive(&RamDisk::new());
    let base = home.start_archive(&mut dst, plan(6000), [3; 32]).unwrap();
    let initial = worth_store::Store::activate_archive(home.archive_control(), &base).unwrap();
    let before = home.media_counters();
    let branch = home
        .fork(MAIN, DurabilityPolicy::MemoryOnly, ForkNote::None)
        .unwrap();
    let mut last = home.last_lsn();
    for _ in 0..100 {
        let result = home.act(branch, |tx| tx.create(NODE, 0, SCOPE));
        match result {
            Ok(_) => {
                last = home.last_lsn();
                assert_eq!(home.media_counters().since(&before).full_syncs, 0);
            }
            Err(Error::Store(Storage::ArchivePressure)) => break,
            other => panic!("unexpected speculative append {other:?}"),
        }
    }
    assert_eq!(home.last_lsn(), last);
    // One WAL full sync plus one durable_tail sync on archive-tail coverage.
    assert_eq!(home.media_counters().since(&before).full_syncs, 2);
    let waiting = worth_store::Store::archive_status(home.archive_control())
        .unwrap()
        .unwrap();
    assert_eq!(waiting.acknowledged, initial.acknowledged);
    assert!(waiting.held_bytes > initial.held_bytes);
    let view = home.view(branch, principal(1), None).unwrap();
    assert_eq!(home.shown_prefix(&view).unwrap(), Some(last.get()));
    drop(view);
    drain(&home, &mut dst);
    home.checkpoint().unwrap();
    home.act(branch, |tx| tx.create(NODE, 0, SCOPE)).unwrap();
    drain(&home, &mut dst);
}
