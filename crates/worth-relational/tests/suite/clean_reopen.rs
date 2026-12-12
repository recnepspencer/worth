//! Cold admission, the first writer, and the boundary between them.
mod wal_adoption;
use std::time::Duration;

use worth_relational::{
    no_record, CommitOutcome, Dispatch, DriverOutcome, EffectDriver, EffectIntent, EffectState,
    Home, OpenReport, Probe, ReconcileOutcome, MAIN,
};
use worth_store::{FaultEffect::*, FaultPlan, MediaOp, RamDisk, RamMedia};
use worth_value::{Timestamp, Value};

use super::effect_ledger::{enqueue, provider};
use super::fixture::{clock, config, label, open, principal, schema, LENGTH};

fn clean() -> RamDisk {
    let disk = RamDisk::new();
    open(&disk, schema(), &clock()).close(no_record).unwrap();
    disk
}

fn reopen(disk: &RamDisk) -> (Home, OpenReport) {
    Home::open(RamMedia::new(disk), schema(), config(&clock())).unwrap()
}

fn unchanged(home: &Home) {
    let m = home.store().media_counters();
    assert!(m.reads > 0);
    assert_eq!(
        (
            m.writes,
            m.write_bytes,
            m.syncs(),
            m.atomic_replaces,
            m.truncations,
            m.removals
        ),
        (0, 0, 0, 0, 0, 0)
    );
}

#[test]
fn cold_open_one_row_and_unchanged_close_only_read_media() {
    for rows in [1, 1024] {
        let disk = RamDisk::new();
        let home = open(&disk, schema(), &clock());
        let id = home
            .act(MAIN, |tx| {
                for i in 1..rows {
                    label(tx, &format!("row{i}"), i);
                }
                Ok(label(tx, "cold", 0))
            })
            .unwrap()
            .0;
        home.close(no_record).unwrap();
        drop(home);
        disk.crash();
        let (home, report) = reopen(&disk);
        assert!(report.from_checkpoint && !report.writer_active);
        assert_eq!((report.replayed, report.checkpoint_loads), (0, 0));
        assert!(Home::open(RamMedia::new(&disk), schema(), config(&clock())).is_err());
        assert_eq!(
            home.begin(MAIN, None).unwrap().get(id, LENGTH).unwrap(),
            Some(vec![Value::Int(4)])
        );
        unchanged(&home);
        home.close(no_record).unwrap();
        unchanged(&home);
    }
}

#[test]
fn only_the_first_writer_after_repeated_reads_advances_the_epoch_and_incarnation() {
    let disk = clean();
    for _ in 0..4 {
        let (home, report) = reopen(&disk);
        assert_eq!(
            (report.epoch, report.incarnation, report.writer_active),
            (1, 1, false)
        );
        unchanged(&home);
    }
    let (home, _) = reopen(&disk);
    let base = home.store().durable_lsn();
    for i in 0..2 {
        let receipt = home
            .act(MAIN, |tx| tx.put_record(principal(7), vec![Value::UInt(i)]))
            .unwrap()
            .1;
        assert_eq!(receipt.lsn(), base + 2 + i);
    }
    let records = home
        .store()
        .read_durable_range(base, base + 3)
        .unwrap()
        .records()
        .unwrap();
    assert_eq!(records.len(), 3);
    assert!(records
        .iter()
        .all(|record| record.stamp().epoch().get() == 2));
    drop(home);
    disk.crash();
    let (home, report) = reopen(&disk);
    assert!(report.writer_active);
    assert_eq!(
        (report.epoch, report.incarnation, report.replayed),
        (3, 3, 3)
    );
    assert_eq!(
        home.home_records().unwrap().get(principal(7)).unwrap(),
        Some(vec![Value::UInt(1)])
    );
}

#[test]
fn interrupted_activation_never_issues_a_lease_or_reuses_a_reserved_epoch() {
    use MediaOp::*;
    for (op, nth, edge, epoch, replayed) in [
        (Sync, 1, CrashBefore, 2, 0),
        (Sync, 1, CrashAfter, 3, 1),
        (AtomicReplace, 1, CrashBefore, 1, 0),
        (AtomicReplace, 1, CrashAfter, 2, 0),
        (Append, 1, CrashBefore, 2, 0),
        (Append, 1, TornWrite { keep: 7 }, 3, 0),
        (AtomicReplace, 2, CrashAfter, 3, 1),
    ] {
        let disk = clean();
        let plan = FaultPlan::crash_at(op, nth, edge);
        let (home, report) = Home::open(
            RamMedia::with_faults(&disk, plan),
            schema(),
            config(&clock()),
        )
        .unwrap();
        assert!(!report.writer_active);
        assert!(home.stage_blob().is_err(), "{plan:?}");
        assert_eq!(disk.crashes(), 1, "{plan:?}");
        drop(home);
        let (home, report) = reopen(&disk);
        assert_eq!(
            (report.epoch, report.replayed),
            (epoch, replayed),
            "{plan:?}"
        );
        assert_eq!(report.writer_active, epoch == 3);
        if matches!(edge, TornWrite { .. }) {
            assert_eq!(home.store().media_counters().truncations, 1);
        }
        assert!(home
            .home_records()
            .unwrap()
            .get(principal(7))
            .unwrap()
            .is_none());
        home.act(MAIN, |tx| tx.put_record(principal(7), vec![Value::UInt(2)]))
            .unwrap();
        assert_eq!(home.store().epoch().get(), if epoch == 1 { 2 } else { 3 });
    }
}

#[test]
fn ambiguous_manifest_failure_fuses_cold_reads_and_refuses_leases_and_retries() {
    let disk = clean();
    let plan = FaultPlan::crash_at(MediaOp::AtomicReplace, 1, VisibleReplaceSyncFailure);
    let (home, _) = Home::open(
        RamMedia::with_faults(&disk, plan),
        schema(),
        config(&clock()),
    )
    .unwrap();
    let blobs = home.store().blobs().clone();
    assert!(blobs.writer().is_err());
    assert_eq!(home.store().epoch().get(), 1);
    assert!(home.stage_blob().is_err());
    assert!(home.branch(MAIN).is_ok());
    assert_eq!(
        home.store().checkpoint_reader().err(),
        Some(worth_store::Error::Poisoned)
    );
    assert_eq!(home.store().media_counters().writes, 0);
}

#[test]
fn the_first_blob_lease_is_fenced_and_parked_leases_age_even_without_edits() {
    let disk = clean();
    let (home, _) = reopen(&disk);
    let before = home.store().durable_lsn();
    let mut writer = home.stage_blob().unwrap();
    let lease = writer.lease();
    assert_eq!(lease.get() >> 32, 2);
    assert_eq!(home.store().epoch().get(), 2);
    assert_eq!(home.store().durable_lsn(), before + 1);
    // Persist only the lease header, avoiding an unrelated blob segment repair.
    writer.flush().unwrap();
    drop(writer);
    home.close(no_record).unwrap();
    drop(home);
    for epoch in 3..=5 {
        let (home, report) = reopen(&disk);
        assert_eq!(
            (report.epoch, report.replayed, report.writer_active),
            (epoch, 0, true)
        );
        assert_eq!(
            home.store().blobs().staged_leases().contains(&lease),
            epoch <= 4
        );
        home.close(no_record).unwrap();
    }
    assert!(!reopen(&disk).1.writer_active);
}

#[test]
fn an_advanced_read_clock_survives_close_and_a_wall_clock_rollback() {
    let disk = clean();
    let later = clock();
    later.advance(Duration::from_secs(90)).unwrap();
    let home = open(&disk, schema(), &later);
    let observed = home.clock().unwrap();
    unchanged(&home);
    home.close(no_record).unwrap();
    drop(home);
    disk.crash();
    let (home, report) = reopen(&disk);
    assert!(!report.writer_active);
    assert_eq!(home.clock().unwrap(), observed);
}

struct LostReply<'a>(&'a Home, &'a RamDisk);

impl EffectDriver for LostReply<'_> {
    fn dispatch(&self, _: &Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        self.0.checkpoint().unwrap();
        self.1.crash();
        DriverOutcome::Completed
    }
    fn reconcile(&self, _: &Probe<'_>) -> ReconcileOutcome {
        panic!("unexpected probe")
    }
}

#[test]
fn a_checkpointed_flight_is_abandoned_immediately_and_probed_only_after_activation() {
    let disk = RamDisk::new();
    let home = open(&disk, schema(), &clock());
    let id = enqueue(&home, 1);
    assert!(home.drive_effects(&LostReply(&home, &disk), 1).is_err());
    drop(home);
    let (home, report) = reopen(&disk);
    assert!(!report.writer_active);
    assert!(matches!(
        home.effect(id).unwrap().state(),
        EffectState::InFlight { .. }
    ));
    assert_eq!(home.census().unwrap().in_flight_effects, 0);
    assert_eq!(
        home.next_due().unwrap(),
        Some(Timestamp::from_unix_micros(0))
    );
    unchanged(&home);
    home.close(no_record).unwrap();
    drop(home);
    let plan = FaultPlan::crash_at(MediaOp::AtomicReplace, 2, CrashBefore);
    let home = Home::open(
        RamMedia::with_faults(&disk, plan),
        schema(),
        config(&clock()),
    )
    .unwrap()
    .0;
    assert!(home.drive_effects(&LostReply(&home, &disk), 1).is_err());
    drop(home);
    // The lost manifest reply followed the shared full sync. The probe
    // reservation survived too. Honor its deadline before trying again.
    let time = clock();
    let home = open(&disk, schema(), &time);
    assert_eq!(home.effect(id).unwrap().state(), EffectState::Uncertain);
    let due = home.next_due().unwrap().unwrap();
    let wait = due.unix_micros() - home.clock().unwrap().unix_micros();
    time.advance(Duration::from_micros(u64::try_from(wait).unwrap()))
        .unwrap();
    let driver = provider(DriverOutcome::Completed);
    let result = home.drive_effects(&driver, 1).unwrap();
    assert_eq!((result.dispatched, result.reconciled), (0, 1));
    assert_eq!(home.effect(id).unwrap().state(), EffectState::Completed);
}

#[test]
fn a_dirty_suffix_must_sync_before_recovery_can_expose_it() {
    let disk = clean();
    let (home, _) = reopen(&disk);
    home.act(MAIN, |tx| tx.put_record(principal(7), vec![Value::UInt(1)]))
        .unwrap();
    drop(home);
    let plan = FaultPlan::crash_at(MediaOp::Sync, 1, CrashBefore);
    assert!(Home::open(
        RamMedia::with_faults(&disk, plan),
        schema(),
        config(&clock())
    )
    .is_err());
    assert_eq!(disk.crashes(), 1);
    let (home, report) = reopen(&disk);
    assert!(report.writer_active);
    assert_eq!(report.replayed, 2);
    assert_eq!(
        home.home_records().unwrap().get(principal(7)).unwrap(),
        Some(vec![Value::UInt(1)])
    );
}

#[test]
fn clean_admission_checks_the_schema_before_reserving() {
    let disk = clean();
    let incompatible = worth_relational::Schema::builder().build().unwrap();
    assert!(matches!(
        Home::open(RamMedia::new(&disk), incompatible, config(&clock())),
        Err(worth_relational::Error::Schema(
            "incompatible index or derived declarations"
        ))
    ));
    let (_, report) = reopen(&disk);
    assert_eq!((report.epoch, report.writer_active), (1, false));
}

#[test]
fn simultaneous_first_writers_publish_a_single_incarnation() {
    let disk = clean();
    let (home, _) = reopen(&disk);
    let start = std::sync::Barrier::new(4);
    let base = home.store().durable_lsn();
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                start.wait();
                let lease = home.stage_blob().unwrap();
                assert_eq!(home.store().durable_lsn(), base + 1);
                assert_eq!(lease.lease().get() >> 32, 2);
            });
        }
    });
    assert_eq!(home.store().durable_lsn(), base + 1);
}

#[test]
fn a_draft_lease_cannot_fence_a_holder_when_reservation_fails() {
    use super::fixture::{admit, labelled, SCOPE};
    use worth_authz::Ability;
    let disk = RamDisk::new();
    let home = open(&disk, schema(), &clock());
    let subject = labelled(&home, "subject", 0);
    let actor = principal(1);
    admit(&home, actor, SCOPE, &[Ability::Read, Ability::Write]);
    home.act(MAIN, |tx| tx.set_principal(subject, true))
        .unwrap();
    home.close(no_record).unwrap();
    drop(home);
    let plan = FaultPlan::crash_at(MediaOp::AtomicReplace, 1, CrashBefore);
    let home = Home::open(
        RamMedia::with_faults(&disk, plan),
        schema(),
        config(&clock()),
    )
    .unwrap()
    .0;
    let mut tx = home.begin(MAIN, Some(actor)).unwrap();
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
