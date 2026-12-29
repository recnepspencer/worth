//! A clean reopen's first attempted write that admission refuses leaves
//! the image as it was: no epoch reserved, no incarnation logged, nothing
//! written, synced or replaced, so the next open is still clean.
use std::sync::Arc;
use std::time::Duration;

use sha2::{Digest, Sha256};
use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_home::{CommitOutcome, Home};
use worth_relational::{ConflictReason, Error, ObservationRevision, MAIN};
use worth_store::{RamDisk, RamMedia};
use worth_value::{InlineBytes, ManualClock, Timestamp, Value};

use super::fixture::{
    admit, clock, config, label, labelled, lifecycle, open, principal, schema, text, LABEL, SCOPE,
};

/// Asserts `home` performed only reads.
fn check(home: &Home) {
    let m = home.media_counters();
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

/// Closes `home` and reopens `disk` clean.
fn reopen(disk: &RamDisk, home: Home, clock: &Arc<ManualClock>) -> Home {
    home.close().unwrap();
    drop(home);
    let (home, report) = Home::open(RamMedia::new(disk), schema(), config(clock)).unwrap();
    assert!(!report.writer_active);
    check(&home);
    home
}

/// Drops `home` after a refusal: the next open runs as the same epoch,
/// still deferred, so the refusal reserved nothing.
fn unreserved(disk: &RamDisk, home: Home, clock: &Arc<ManualClock>) {
    let epoch = home.epoch();
    drop(home);
    let (home, report) = Home::open(RamMedia::new(disk), schema(), config(clock)).unwrap();
    assert_eq!((home.epoch(), report.writer_active), (epoch, false));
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
    let mut tx = home.begin(MAIN, Some(writer.into())).unwrap();
    tx.put(node, LABEL, vec![text("late"), Value::Int(2)])
        .unwrap();
    time.advance(Duration::from_secs(2)).unwrap();
    assert!(matches!(
        home.commit(tx),
        CommitOutcome::ProvenNoEffect(Error::Authz(_))
    ));
    check(&home);
    // The refusal read a later clock; only a close keeps it.
    drop(home);
    let (home, report) = Home::open(RamMedia::new(&disk), schema(), config(&time)).unwrap();
    assert!(!report.writer_active);
    check(&home);
}

#[test]
fn a_failed_invariant_leaves_the_first_publication_for_a_later_valid_action() {
    let (disk, time) = (RamDisk::new(), clock());
    let home = reopen(&disk, open(&disk, schema(), &time), &time);
    let base = home.last_lsn().get();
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
    assert_eq!(home.last_lsn().get(), base + 2);
    let io = home.media_counters();
    assert_eq!((io.writes, io.full_syncs, io.atomic_replaces), (2, 2, 1));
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
    unreserved(&disk, home, &time);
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
    unreserved(&disk, home, &time);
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
    let mut tx = home.begin(MAIN, Some(actor.into())).unwrap();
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

/// A derived output long enough to be stored outside its row.
fn output() -> Vec<u8> {
    vec![b'o'; worth_relational::SPILL_THRESHOLD_BYTES]
}

/// A refused commit's derived blob waits in memory for a cut to admit the
/// commit, so the refusal writes nothing: no blob, no epoch, no
/// incarnation, no record. The accepted commit after it stores its blob
/// and logs the incarnation it still owes with its own record.
#[test]
fn a_refused_producer_commit_logs_nothing_and_an_accepted_one_survives_power_loss() {
    use super::fixture::{LENGTH, NODE};
    use worth_authz::FieldPolicy;
    use worth_relational::{AspectDecl, DerivedDecl, DerivedOutput, Schema};
    let schema = || {
        Schema::builder()
            .table(NODE)
            .aspect(AspectDecl::fields(LABEL, NODE, &[FieldPolicy::Open; 2]))
            .aspect(AspectDecl::fields(LENGTH, NODE, &[FieldPolicy::Open]))
            .derived(DerivedDecl::new(LENGTH, &[LABEL], |_, _| {
                Ok(DerivedOutput::Inline(vec![Value::Bytes(
                    InlineBytes::try_new(output()).unwrap(),
                )]))
            }))
            .build()
            .unwrap()
    };
    let (disk, time) = (RamDisk::new(), clock());
    open(&disk, schema(), &time).close().unwrap();
    let home = open(&disk, schema(), &time);
    let base = home.last_lsn().get();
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
    assert_eq!(home.last_lsn().get(), base);
    let epoch = home.epoch().get();
    let node = labelled(&home, "accepted", 2);
    assert_eq!(home.last_lsn().get(), base + 2);
    drop(home);
    disk.crash();
    let home = open(&disk, schema(), &time);
    assert_eq!(home.epoch().get(), epoch + 1);
    let row = home
        .begin(MAIN, None)
        .unwrap()
        .get(node, LENGTH)
        .unwrap()
        .unwrap();
    assert_eq!(
        row[0],
        Value::Bytes(InlineBytes::try_new(output()).unwrap())
    );
    let id = worth_store::BlobId::from_bytes(Sha256::digest(output()).into());
    assert_eq!(home.blobs().read_all(id).unwrap(), output());
}

#[test]
fn an_empty_action_and_a_closed_staging_door_do_not_start_a_writer() {
    let (disk, time) = (RamDisk::new(), clock());
    let home = reopen(&disk, open(&disk, schema(), &time), &time);
    assert!(home.commit(home.begin(MAIN, None).unwrap()).is_committed());
    check(&home);
    home.close().unwrap();
    assert!(matches!(home.stage_blob(), Err(Error::HomeClosed)));
    check(&home);
    unreserved(&disk, home, &time);
}

#[test]
fn a_first_action_larger_than_a_group_still_follows_its_incarnation() {
    let (disk, time) = (RamDisk::new(), clock());
    let home = reopen(&disk, open(&disk, schema(), &time), &time);
    let base = home.last_lsn().get();
    let fields = vec![text(&"x".repeat(1024))];
    home.act(MAIN, |tx| {
        for n in 1..=300 {
            tx.put_record(principal(n), fields.clone())?;
        }
        Ok(())
    })
    .unwrap();
    let limit = worth_store::BatchingPolicy::default().max_batch_bytes() as u64;
    assert!(home.media_counters().write_bytes > limit);
    assert_eq!(home.last_lsn().get(), base + 2);
    drop(home);
    disk.crash();
    let home = open(&disk, schema(), &time);
    assert_eq!(
        home.home_records().unwrap().get(principal(300)).unwrap(),
        Some(fields)
    );
}
