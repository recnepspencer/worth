//! Admission must reject the first attempted write without changing the image.
use super::fixture::{
    admit, clock, config, label, labelled, lifecycle, open, principal, schema, text, LABEL, SCOPE,
};
use std::sync::Arc;
use std::time::Duration;
use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_relational::{
    no_record, CommitOutcome, ConflictReason, Error, Home, ObservationRevision, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::{Timestamp, Value};

fn check(home: &Home) {
    let m = home.store().media_counters();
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
    assert!(!home.store().epoch_reserved());
}

fn reopen(disk: &RamDisk, home: Home, clock: &Arc<worth_value::ManualClock>) -> Home {
    home.close(no_record).unwrap();
    drop(home);
    let (home, report) = Home::open(RamMedia::new(disk), schema(), config(clock)).unwrap();
    assert!(!report.writer_active);
    check(&home);
    home
}

#[test]
fn a_lapsed_grant_refuses_before_reservation() {
    let (disk, time) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &time);
    let node = labelled(&home, "draft", 1);
    let writer = principal(1);
    home.act(MAIN, |tx| {
        tx.set_principal(writer, true)?;
        lifecycle(tx, writer, MAIN)?;
        tx.grant(
            &Grant::allow(
                principal(88),
                writer,
                Rights::of(&[Ability::Write]),
                GrantTarget::Scope(SCOPE),
            )
            .expiring_at(Timestamp::from_unix_micros(2_000_000)),
        )
    })
    .unwrap();
    let home = reopen(&disk, home, &time);
    let mut tx = home.begin(MAIN, Some(writer)).unwrap();
    tx.put(node, LABEL, vec![text("late"), Value::Int(2)])
        .unwrap();
    time.advance(Duration::from_secs(2)).unwrap();
    assert!(matches!(
        home.commit(tx),
        CommitOutcome::ProvenNoEffect(Error::Authz(_))
    ));
    check(&home);
}

#[test]
fn a_failed_invariant_leaves_the_first_publication_for_a_later_valid_action() {
    let (disk, time) = (RamDisk::new(), clock());
    let home = reopen(&disk, open(&disk, schema(), &time), &time);
    let base = home.store().last_lsn().get();
    let mut tx = home.begin(MAIN, None).unwrap();
    label(&mut tx, "bad", -1);
    assert!(matches!(
        home.commit(tx),
        CommitOutcome::ProvenNoEffect(Error::RuleViolated {
            rule: "rank is non-negative",
            ..
        })
    ));
    check(&home);
    labelled(&home, "good", 1);
    assert_eq!(home.store().durable_lsn(), base + 2);
    let io = home.store().media_counters();
    assert_eq!((io.writes, io.full_syncs, io.atomic_replaces), (1, 2, 2));
}

#[test]
fn an_already_moved_head_refuses_without_reservation() {
    let (disk, time) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &time);
    let stale = home.expected_head(MAIN).unwrap();
    labelled(&home, "moved", 1);
    let home = reopen(&disk, home, &time);
    let mut tx = home.begin(MAIN, None).unwrap();
    assert!(matches!(
        tx.expect_head(&stale),
        Err(Error::HeadMoved { .. })
    ));
    label(&mut tx, "attempt", 2);
    assert!(matches!(
        home.commit(tx),
        CommitOutcome::ProvenNoEffect(Error::HeadMoved { .. })
    ));
    check(&home);
}

#[test]
fn an_observation_replaced_before_the_lane_decision_leaves_no_writes() {
    let (disk, time) = (RamDisk::new(), clock());
    let home = reopen(&disk, open(&disk, schema(), &time), &time);
    let slot = Arc::new(ObservationRevision::new("health", principal(2), 1));
    let mut tx = home.begin(MAIN, None).unwrap();
    tx.require_observation(&slot, Timestamp::from_unix_micros(5_000_000))
        .unwrap();
    label(&mut tx, "attempt", 1);
    slot.advance(2).unwrap();
    assert!(matches!(
        home.commit(tx),
        CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ObservationUnavailable))
    ));
    check(&home);
}

#[test]
fn a_draft_lease_that_expires_before_commit_cannot_advance_the_image() {
    let (disk, time) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &time);
    let subject = labelled(&home, "subject", 1);
    let actor = principal(1);
    admit(&home, actor, SCOPE, &[Ability::Read, Ability::Write]);
    home.act(MAIN, |tx| tx.set_principal(subject, true))
        .unwrap();
    let home = reopen(&disk, home, &time);
    let mut tx = home.begin(MAIN, Some(actor)).unwrap();
    assert!(matches!(
        home.acquire_lease(&mut tx, subject, actor, None, Duration::ZERO),
        Err(Error::Schema(_))
    ));
    check(&home);
    home.acquire_lease(&mut tx, subject, actor, None, Duration::from_secs(1))
        .unwrap();
    time.advance(Duration::from_secs(2)).unwrap();
    assert!(matches!(
        home.commit(tx),
        CommitOutcome::ProvenNoEffect(Error::LeaseChanged)
    ));
    check(&home);
}

#[test]
fn a_producer_blob_waits_for_the_observation_fence_and_is_durable_before_its_row() {
    use super::fixture::{LENGTH, NODE};
    use worth_authz::FieldPolicy;
    use worth_relational::{AspectDecl, DerivedDecl, DerivedOutput, Schema};
    let schema = || {
        Schema::builder()
            .table(NODE)
            .aspect(AspectDecl::fields(LABEL, NODE, &[FieldPolicy::Open; 2]))
            .aspect(AspectDecl::fields(LENGTH, NODE, &[FieldPolicy::Open]))
            .derived(DerivedDecl::new(LENGTH, &[LABEL], |_, _| {
                Ok(DerivedOutput::Blob(b"output".to_vec()))
            }))
            .build()
            .unwrap()
    };
    let (disk, time) = (RamDisk::new(), clock());
    open(&disk, schema(), &time).close(no_record).unwrap();
    let home = open(&disk, schema(), &time);
    let slot = Arc::new(ObservationRevision::new("health", principal(2), 1));
    let mut tx = home.begin(MAIN, None).unwrap();
    tx.require_observation(&slot, Timestamp::from_unix_micros(5_000_000))
        .unwrap();
    label(&mut tx, "attempt", 1);
    slot.advance(2).unwrap();
    assert!(matches!(
        home.commit(tx),
        CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ObservationUnavailable))
    ));
    check(&home);
    let node = labelled(&home, "accepted", 2);
    drop(home);
    disk.crash();
    let home = open(&disk, schema(), &time);
    let row = home
        .begin(MAIN, None)
        .unwrap()
        .get(node, LENGTH)
        .unwrap()
        .unwrap();
    let Value::Blob(blob) = &row[0] else {
        panic!("missing output")
    };
    let id = worth_store::BlobId::from_bytes(blob.chunk_root());
    assert_eq!(home.store().blobs().read_all(id).unwrap(), b"output");
}

#[test]
fn an_empty_action_and_a_closed_staging_door_do_not_start_a_writer() {
    let (disk, time) = (RamDisk::new(), clock());
    let home = reopen(&disk, open(&disk, schema(), &time), &time);
    assert!(home.commit(home.begin(MAIN, None).unwrap()).is_committed());
    check(&home);
    home.close(no_record).unwrap();
    assert!(matches!(home.stage_blob(), Err(Error::HomeClosed)));
    check(&home);
}

#[test]
fn a_shared_first_append_recovers_only_complete_frames_and_never_reuses_their_epoch() {
    use worth_store::{FaultEffect::*, FaultPlan, MediaOp::*};
    // Measure the incarnation alone so a codec change cannot shift the
    // tear out of the second frame.
    let (disk, time) = (RamDisk::new(), clock());
    let home = reopen(&disk, open(&disk, schema(), &time), &time);
    let _lease = home.stage_blob().unwrap();
    let prefix = usize::try_from(home.store().media_counters().write_bytes).unwrap();
    for (op, nth, edge, replayed) in [
        (Append, 1, CrashBefore, 0),
        (Append, 1, TornWrite { keep: 7 }, 0),
        (Append, 1, TornWrite { keep: prefix + 7 }, 1),
        (AtomicReplace, 2, CrashAfter, 2),
    ] {
        let (disk, time) = (RamDisk::new(), clock());
        open(&disk, schema(), &time).close(no_record).unwrap();
        let plan = FaultPlan::crash_at(op, nth, edge);
        let (home, _) =
            Home::open(RamMedia::with_faults(&disk, plan), schema(), config(&time)).unwrap();
        let mut tx = home.begin(MAIN, None).unwrap();
        tx.put_record(principal(7), vec![Value::UInt(1)]).unwrap();
        assert!(
            matches!(home.commit(tx), CommitOutcome::Indeterminate(_)),
            "{plan:?}"
        );
        assert_eq!(disk.crashes(), 1);
        drop(home);
        let (home, report) = Home::open(RamMedia::new(&disk), schema(), config(&time)).unwrap();
        assert_eq!(report.replayed, replayed, "{plan:?}");
        assert_eq!(
            home.home_records().unwrap().get(principal(7)).unwrap(),
            (replayed == 2).then(|| vec![Value::UInt(1)])
        );
        labelled(&home, "next", 1);
        assert_eq!(home.store().epoch().get(), 3);
    }
}

#[test]
fn a_first_action_larger_than_a_group_still_follows_its_incarnation() {
    let (disk, time) = (RamDisk::new(), clock());
    let home = reopen(&disk, open(&disk, schema(), &time), &time);
    let base = home.store().durable_lsn();
    let fields = vec![text(&"x".repeat(1024))];
    home.act(MAIN, |tx| {
        for n in 1..=300 {
            tx.put_record(principal(n), fields.clone())?;
        }
        Ok(())
    })
    .unwrap();
    assert!(home.store().media_counters().write_bytes > worth_store::Store::MAX_BATCH_BYTES as u64);
    assert_eq!(home.store().durable_lsn(), base + 2);
    drop(home);
    disk.crash();
    let home = open(&disk, schema(), &time);
    assert_eq!(
        home.home_records().unwrap().get(principal(300)).unwrap(),
        Some(fields)
    );
}
