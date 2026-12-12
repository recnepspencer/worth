//! A first write must not strand the home on storage unwind.
use super::*;
use crate::suite::fixture::{NODE, SCORE};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc;
use worth_authz::FieldPolicy;
use worth_relational::{
    no_note, no_record, AspectDecl, DerivedDecl, DerivedOutput, DurabilityPolicy, Schema,
};

fn outputs() -> Schema {
    Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(LABEL, NODE, &[FieldPolicy::Open; 2]))
        .aspect(AspectDecl::fields(LENGTH, NODE, &[FieldPolicy::Open]))
        .aspect(AspectDecl::fields(SCORE, NODE, &[FieldPolicy::Open]))
        .derived(DerivedDecl::new(LENGTH, &[LABEL], |_, inputs| {
            if inputs[0].is_none() {
                return Ok(DerivedOutput::Absent);
            }
            Ok(DerivedOutput::Blob(b"produced".to_vec()))
        }))
        .build()
        .unwrap()
}

fn reopened(gated: Gated, gate: &Arc<Gate>) -> Home {
    let disk = RamDisk::new();
    let home = Home::open(RamMedia::new(&disk), outputs(), config(&clock()))
        .unwrap()
        .0;
    home.close(no_record).unwrap();
    drop(home);
    let (home, report) = Home::open_shared(
        GatedMedia::new(&disk, gated, gate),
        outputs(),
        config(&clock()),
    )
    .unwrap();
    assert!(!report.writer_active);
    home
}

fn check_unwind(gated: Gated) {
    let home = reopened(gated, &Arc::default());
    let mut tx = home.begin(MAIN, None).unwrap();
    if matches!(gated, Gated::PanicAtReservation) {
        tx.put_record(principal(4), vec![Value::UInt(1)]).unwrap();
    } else {
        label(&mut tx, "attempt", 1);
    }
    let owner = home.clone();
    let (done, finished) = mpsc::channel();
    std::thread::spawn(move || {
        let panicked = catch_unwind(AssertUnwindSafe(|| owner.commit(tx))).is_err();
        let read = owner.unshown_deltas();
        let close = owner.close(no_record);
        drop(done.send((panicked, read, close)));
    });
    let (panicked, read, close) = finished
        .recv_timeout(Duration::from_secs(10))
        .expect("publication failed to unwind");
    assert!(panicked);
    assert!(matches!(read, Err(Error::Poisoned)));
    assert!(matches!(close, Err(Error::Poisoned)));
}

#[test]
fn a_reservation_panic_unlocks_and_poison_wakes_the_home() {
    check_unwind(Gated::PanicAtReservation);
}

#[test]
fn a_producer_sync_panic_unlocks_and_poison_wakes_the_home() {
    check_unwind(Gated::PanicAtBlobSync);
}

#[test]
fn even_an_active_writer_refuses_a_stale_head_before_staging_a_blob() {
    let home = reopened(Gated::BlobSync, &Arc::default());
    let mut producer = home.begin(MAIN, None).unwrap();
    producer
        .expect_head(&home.expected_head(MAIN).unwrap())
        .unwrap();
    label(&mut producer, "stale", 1);
    home.act(MAIN, |tx| {
        let node = tx.create(NODE, 0, SCOPE)?;
        tx.put(node, SCORE, vec![Value::Int(1)])
    })
    .unwrap();
    assert!(home.store().epoch_reserved());
    let before = home.store().media_counters();
    assert!(matches!(
        home.commit(producer),
        CommitOutcome::ProvenNoEffect(Error::HeadMoved { branch: MAIN })
    ));
    let io = home.store().media_counters().since(&before);
    assert_eq!((io.writes, io.syncs(), io.atomic_replaces), (0, 0, 0));
    assert!(home.store().blobs().blob_ids().is_empty());
}

#[test]
fn a_revision_lost_during_staging_refuses_the_row_and_releases_the_blob_pin() {
    let gate = Arc::new(Gate::default());
    let home = reopened(Gated::BlobSync, &gate);
    let slot = Arc::new(ObservationRevision::new("health", principal(2), 1));
    let mut tx = home.begin(MAIN, None).unwrap();
    tx.require_observation(&slot, Timestamp::from_unix_micros(5_000_000))
        .unwrap();
    label(&mut tx, "stale", 1);
    let before = home.store().last_lsn();
    gate.arm();
    let owner = home.clone();
    let pending = spawn(move || owner.commit(tx));
    gate.await_parked();
    slot.advance(2).unwrap();
    gate.release();
    assert!(matches!(
        pending.finish("revoked producer"),
        CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ObservationUnavailable))
    ));
    assert_eq!(home.store().last_lsn(), before);
    let swept = home
        .reclaim_blobs(worth_store::ReclaimLimits::UNBOUNDED)
        .unwrap();
    assert_eq!(swept.objects_removed, 1);
}

#[test]
fn a_slow_producer_sync_does_not_block_an_unrelated_durable_branch() {
    stalled_producer(false);
}

#[test]
fn same_branch_waiters_cannot_block_main_and_a_moved_head_refuses_the_producer() {
    stalled_producer(true);
}

fn stalled_producer(queue_siblings: bool) {
    let gate = Arc::new(Gate::default());
    let home = reopened(Gated::BlobSync, &gate);
    let plain = home
        .act(MAIN, |tx| {
            let n = tx.create(NODE, 0, SCOPE)?;
            tx.put(n, SCORE, vec![Value::Int(0)])?;
            Ok(n)
        })
        .unwrap()
        .0;
    let branch = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
        .unwrap();
    let mut producer = home.begin(branch, None).unwrap();
    if queue_siblings {
        producer
            .expect_head(&home.expected_head(branch).unwrap())
            .unwrap();
    }
    label(&mut producer, "slow", 1);
    let mut independent = home.begin(MAIN, None).unwrap();
    independent.put(plain, SCORE, vec![Value::Int(1)]).unwrap();
    gate.arm();
    let owner = home.clone();
    let slow = spawn(move || owner.commit(producer));
    gate.await_parked();
    let mut siblings = Vec::new();
    if queue_siblings {
        for n in [2, 3] {
            let mut tx = home.begin(branch, None).unwrap();
            tx.put(plain, SCORE, vec![Value::Int(n)]).unwrap();
            let owner = home.clone();
            siblings.push(spawn(move || owner.commit(tx)));
        }
        // A blocked leader leaves its follower queued. A free branch
        // may instead complete both before the test thread runs.
        let timer = SystemClock::default();
        let start = timer.monotonic();
        while home.queued_commits() == 0 && !siblings.iter_mut().all(Running::finished) {
            assert!(timer.monotonic().saturating_duration_since(start) < DEADLOCK);
            std::thread::yield_now();
        }
    }
    let (sent, done) = mpsc::channel();
    let fast = spawn(move || drop(sent.send(home.commit(independent))));
    let result = done.recv_timeout(Duration::from_secs(10));
    let timer = SystemClock::default();
    let start = timer.monotonic();
    while result.is_ok()
        && !siblings.iter_mut().all(Running::finished)
        && timer.monotonic().saturating_duration_since(start) < Duration::from_secs(10)
    {
        std::thread::yield_now();
    }
    let advanced = siblings.iter_mut().all(Running::finished);
    gate.release();
    fast.finish("unrelated publication");
    assert!(result
        .expect("unrelated branch waited for producer sync")
        .is_committed());
    assert!(advanced, "the producer held its branch across sync");
    let outcome = slow.finish("producer");
    if queue_siblings {
        assert!(siblings
            .into_iter()
            .map(|w| w.finish("sibling"))
            .any(|o| o.is_committed()));
        assert!(
            matches!(outcome, CommitOutcome::ProvenNoEffect(Error::HeadMoved { branch: moved }) if moved == branch)
        );
    } else {
        assert!(outcome.is_committed());
    }
}
