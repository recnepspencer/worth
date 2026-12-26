//! A first write interrupted at every media step of its activation: the
//! epoch reservation, the incarnation's frame with the record's, their
//! sync and their coverage. No outcome reuses a reserved epoch, exposes an
//! unsynced record, or loses one whose receipt was lost.
use std::time::Duration;

use worth_home::{CommitOutcome, Home};
use worth_store::{FaultEffect, FaultEffect::*, FaultPlan, Media, MediaOp, RamDisk, RamMedia};

use super::*;

fn faulty(disk: &RamDisk, plan: FaultPlan) -> Home {
    Home::open(
        RamMedia::with_faults(disk, plan),
        schema(),
        config(&clock()),
    )
    .unwrap()
    .0
}

fn put(home: &Home, value: u64) -> Result<(), worth_home::Error> {
    home.act(MAIN, |tx| {
        tx.put_record(principal(7), vec![Value::UInt(value)])
    })
    .map(drop)
}

fn first_write(home: &Home) -> Result<(), worth_home::Error> {
    put(home, 1)
}

/// How much of the activation's append keeps the incarnation's frame
/// whole and the record's frame torn in half, read from the frames a twin
/// of `disk` appended: each starts with its payload's length.
fn second_frame_torn(disk: RamDisk) -> usize {
    let tip = || {
        let files = RamMedia::new(&disk).list("wal").unwrap();
        disk.contents(&format!("wal/{}", files.last().unwrap()))
            .unwrap()
    };
    let before = tip().len();
    let (home, _) = reopen(&disk);
    first_write(&home).unwrap();
    assert_eq!(
        home.media_counters().writes,
        2,
        "one WAL append holds both records plus one durable_tail write"
    );
    let appended = tip().split_off(before);
    let frame = |at: usize| {
        let length = <[u8; 4]>::try_from(&appended[at..at + 4]).unwrap();
        24 + usize::try_from(u32::from_le_bytes(length)).unwrap()
    };
    let (incarnation, record) = (frame(0), frame(frame(0)));
    assert_eq!(incarnation + record, appended.len());
    incarnation + record / 2
}

#[test]
fn an_interrupted_first_write_never_reuses_a_reserved_epoch_or_loses_a_synced_record() {
    use MediaOp::*;
    for build in [clean, logged] {
        let (_, base) = reopen(&build());
        let second = second_frame_torn(build());
        // Whether the reservation landed, whether a repair publishes on
        // open (a torn tail or an uncovered frame), and how many of the
        // incarnation's and the record's frames survive.
        let table: [(MediaOp, u64, FaultEffect, bool, bool, usize); 9] = [
            (AtomicReplace, 1, CrashBefore, false, false, 0),
            (AtomicReplace, 1, CrashAfter, true, false, 0),
            (Append, 1, CrashBefore, true, false, 0),
            (Append, 1, TornWrite { keep: 7 }, true, true, 0),
            // The incarnation's frame is whole; the record's is torn.
            (Append, 1, TornWrite { keep: second }, true, true, 1),
            (Sync, 1, CrashBefore, true, false, 0),
            // The receipt is lost after the sync: the record survives.
            (Sync, 1, CrashAfter, true, true, 2),
            (Write, 1, CrashBefore, true, true, 2),
            (Sync, 2, CrashAfter, true, false, 2),
        ];
        for (op, nth, edge, reserved, repaired, frames) in table {
            let disk = build();
            let crashes = disk.crashes();
            let plan = FaultPlan::crash_at(op, nth, edge);
            let home = faulty(&disk, plan);
            assert!(first_write(&home).is_err(), "{plan:?}");
            assert_eq!(disk.crashes(), crashes + 1, "{plan:?}");
            drop(home);
            let (home, report) = reopen(&disk);
            // A reserved epoch is the manifest's: the next open moves past it.
            assert_eq!(report.epoch, base.epoch + u32::from(reserved), "{plan:?}");
            assert_eq!(report.writer_active, repaired, "{plan:?}");
            assert_eq!(report.replayed, base.replayed + frames, "{plan:?}");
            if matches!(edge, TornWrite { .. }) {
                assert_eq!(home.media_counters().truncations, 1, "{plan:?}");
            }
            assert_eq!(record(&home).is_some(), frames == 2, "{plan:?}");
            let receipt = home
                .act(MAIN, |tx| tx.put_record(principal(8), vec![Value::UInt(2)]))
                .unwrap()
                .1;
            assert_eq!(receipt.stamp().epoch().get(), report.epoch, "{plan:?}");
            assert_eq!(home.epoch().get(), report.epoch, "{plan:?}");
        }
    }
}

#[test]
fn an_interrupted_activation_never_issues_a_lease() {
    use MediaOp::*;
    for (op, nth, edge) in [
        (AtomicReplace, 1, CrashBefore),
        (AtomicReplace, 1, CrashAfter),
        (Append, 1, CrashBefore),
        (Sync, 1, CrashBefore),
        (Write, 1, CrashBefore),
    ] {
        let disk = clean();
        let plan = FaultPlan::crash_at(op, nth, edge);
        let home = faulty(&disk, plan);
        assert!(home.stage_blob().is_err(), "{plan:?}");
        assert_eq!(disk.crashes(), 1, "{plan:?}");
        drop(home);
        let (home, _) = reopen(&disk);
        assert!(home.blobs().staged_leases().is_empty(), "{plan:?}");
    }
}

#[test]
fn the_first_blob_lease_carries_the_reserved_epoch_and_the_incarnation() {
    let disk = clean();
    let (home, report) = reopen(&disk);
    let before = home.last_lsn().get();
    let writer = home.stage_blob().unwrap();
    assert_eq!(writer.lease().get() >> 32, u64::from(report.epoch));
    assert_eq!(home.epoch().get(), report.epoch);
    assert_eq!(home.last_lsn().get(), before + 1);
    drop(writer.abort());
    home.close().unwrap();
    drop(home);
    let (_, reopened) = reopen(&disk);
    assert_eq!(
        (reopened.epoch, reopened.incarnation),
        (report.epoch + 1, report.incarnation + 1)
    );
}

#[test]
fn an_ambiguous_reservation_fuses_writes_but_keeps_cold_reads() {
    let disk = clean();
    let plan = FaultPlan::crash_at(MediaOp::AtomicReplace, 1, VisibleReplaceSyncFailure);
    let home = faulty(&disk, plan);
    let epoch = home.epoch().get();
    assert!(home.stage_blob().is_err());
    assert!(home.blobs().writer().is_err());
    assert!(first_write(&home).is_err());
    assert_eq!(home.epoch().get(), epoch);
    assert!(home.branch(MAIN).is_ok());
    assert_eq!(home.media_counters().writes, 0);
}

#[test]
fn a_draft_lease_cannot_fence_a_holder_when_reservation_fails() {
    use super::super::fixture::{admit, labelled, SCOPE};
    use worth_authz::Ability;
    let disk = RamDisk::new();
    let home = open(&disk, schema(), &clock());
    let subject = labelled(&home, "subject", 0);
    let actor = principal(1);
    admit(&home, actor, SCOPE, &[Ability::Read, Ability::Write]);
    home.act(MAIN, |tx| tx.set_principal(subject, true))
        .unwrap();
    home.close().unwrap();
    drop(home);
    let plan = FaultPlan::crash_at(MediaOp::AtomicReplace, 1, CrashBefore);
    let home = faulty(&disk, plan);
    let mut tx = home.begin(MAIN, Some(actor.into())).unwrap();
    home.acquire_lease(&mut tx, subject, actor, None, Duration::from_secs(5))
        .unwrap();
    unchanged(&home);
    assert!(matches!(home.commit(tx), CommitOutcome::ProvenNoEffect(_)));
    drop(home);
    let (home, _) = reopen(&disk);
    assert!(home
        .view(MAIN, actor, None)
        .unwrap()
        .lease(subject)
        .unwrap()
        .is_none());
    assert_eq!(disk.crashes(), 1);
}
