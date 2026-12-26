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

#[test]
fn replacing_and_deleting_derived_blob_outputs_under_a_hold_matches_replay_without_false_pressure()
{
    use worth_id::SchemaAspectId;
    use worth_relational::{DerivedDecl, DerivedOutput};

    const EXTRA: SchemaAspectId = SchemaAspectId::new(11);
    let derived_schema = || {
        Schema::builder()
            .table(NODE)
            .aspect(AspectDecl::fields(
                LABEL,
                NODE,
                &[FieldPolicy::Open, FieldPolicy::Open],
            ))
            .aspect(AspectDecl::field(EXTRA, NODE, FieldPolicy::Open))
            .aspect(AspectDecl::field(LENGTH, NODE, FieldPolicy::Open))
            .derived(DerivedDecl::tracked(LENGTH, |reads, entity| {
                let Some(cell) = reads.get(entity, LABEL)? else {
                    return Ok(DerivedOutput::Absent);
                };
                let [Value::Int(tag), Value::Int(size)] = cell.as_ref() else {
                    return Ok(DerivedOutput::Absent);
                };
                if *tag < 0 {
                    let _ = reads.get(entity, EXTRA)?;
                }
                let offset = u8::try_from(tag.unsigned_abs() % 26).unwrap();
                let ch = char::from(b'a' + offset);
                let len = usize::try_from(*size).unwrap();
                let text: String = std::iter::repeat_n(ch, len).collect();
                Ok(DerivedOutput::Inline(vec![Value::text(text)]))
            }))
            .build()
            .unwrap()
    };

    let disk = RamDisk::new();
    let home = open(&disk, derived_schema(), &clock());
    let mut dst = archive(&RamDisk::new());
    let (compact_replaced, explicit_deleted, explicit_shrunk) = home
        .act(MAIN, |tx| {
            let a = tx.create(NODE, 0, SCOPE)?;
            tx.put(a, LABEL, vec![Value::Int(1), Value::Int(128 << 10)])?;
            let b = tx.create(NODE, 0, SCOPE)?;
            tx.put(b, LABEL, vec![Value::Int(2), Value::Int(128 << 10)])?;
            let c = tx.create(NODE, 0, SCOPE)?;
            tx.put(c, LABEL, vec![Value::Int(3), Value::Int(128 << 10)])?;
            Ok((a, b, c))
        })
        .unwrap()
        .0;

    // 64 KiB cap is strictly below each 128 KiB prior derived blob, so
    // charging any replaced or deleted `before` blob causes ArchivePressure.
    let base = home
        .start_archive(&mut dst, plan(64 << 10), [3; 32])
        .unwrap();
    worth_store::Store::activate_archive(home.archive_control(), &base).unwrap();
    let held = |h: &Home| {
        worth_store::Store::archive_status(h.archive_control())
            .unwrap()
            .unwrap()
            .held_bytes
    };

    // 1. Compact replace: shrink a 128 KiB spilled derived output to 8 bytes.
    home.act(MAIN, |tx| {
        tx.put(compact_replaced, LABEL, vec![Value::Int(1), Value::Int(8)])
    })
    .unwrap();
    // 2. Explicit delete: delete an entity whose derived output is 128 KiB.
    home.act(MAIN, |tx| tx.delete(explicit_deleted)).unwrap();
    // 3. Explicit replace (read-shape change via tag < 0): shrink 128 KiB -> 20 KiB.
    home.act(MAIN, |tx| {
        tx.put(
            explicit_shrunk,
            LABEL,
            vec![Value::Int(-4), Value::Int(20 << 10)],
        )
    })
    .unwrap();

    let live_held = held(&home);
    assert!(
        (20 << 10..48 << 10).contains(&live_held),
        "live held_bytes should reflect only the new 20 KiB output and small WAL records, got {live_held}"
    );

    drop(home);
    disk.crash();
    let reopened = open(&disk, derived_schema(), &clock());
    assert_eq!(held(&reopened), live_held);
}
