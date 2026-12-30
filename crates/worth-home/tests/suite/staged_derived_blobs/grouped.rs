//! Actions queued behind a leader publish as one cut: only the actions the
//! cut admits store their derived blobs; a refused leader or a fenced
//! follower writes none of its own.
use std::sync::Arc;

use worth_home::{CommitOutcome, Home, HomeConfig};
use worth_id::HomeId;
use worth_relational::Stop;
use worth_relational::{ConflictReason, Error, ObservationRevision, Tx, MAIN};
use worth_store::{RamDisk, RamMedia};
use worth_value::{Clock, ManualClock, MonotonicInstant, SystemClock, Timestamp};

use super::{blob_of, image, name, schema};
use crate::suite::fixture::{clock, principal};
use crate::suite::gates::{spawn, Gate, Running, DEADLOCK};

/// Parks the first wall sample after arming: the leader's, under the
/// writer, while the actions behind it queue.
struct Parked {
    time: Arc<ManualClock>,
    gate: Gate,
}

impl Clock for Parked {
    fn monotonic(&self) -> MonotonicInstant {
        self.time.monotonic()
    }

    fn wall(&self) -> Result<Timestamp, worth_value::Error> {
        self.gate.pass();
        self.time.wall()
    }
}

fn opened(disk: &RamDisk, source: &Arc<Parked>) -> Home {
    let cfg = HomeConfig::new(HomeId::from_bytes([9; 16]), source.clone());
    Home::open(RamMedia::new(disk), schema(), cfg).unwrap().0
}

/// Queues `tx` behind the parked leader.
fn enqueue(home: &Home, tx: Tx) -> Running<CommitOutcome> {
    let count = home.queued_commits();
    let owner = home.clone();
    let mut worker = spawn(move || owner.commit(tx));
    let (timer, at) = (SystemClock::default(), SystemClock::default().monotonic());
    while home.queued_commits() == count {
        assert!(!worker.finished(), "refused before it queued");
        assert!(timer.monotonic().saturating_duration_since(at) < DEADLOCK);
        std::thread::yield_now();
    }
    worker
}

/// A node named `label` whose commit relies on `slot` at revision 1.
fn observing(home: &Home, slot: &Arc<ObservationRevision>, label: &str) -> Tx {
    let mut tx = home.begin(MAIN, None).unwrap();
    tx.require_observation(slot, Timestamp::from_unix_micros(9_000_000))
        .unwrap();
    name(&mut tx, label);
    tx
}

/// Commits a leader relying on an observation, parks it at its wall sample
/// and returns it with the observation it relies on.
fn parked_leader(
    home: &Home,
    source: &Parked,
) -> (Running<CommitOutcome>, Arc<ObservationRevision>) {
    let slot = Arc::new(ObservationRevision::new("bearing", principal(3), 1));
    let leader = observing(home, &slot, "leader");
    source.gate.arm();
    let owner = home.clone();
    let lead = spawn(move || owner.commit(leader));
    source.gate.await_parked();
    (lead, slot)
}

fn unavailable(outcome: CommitOutcome) -> bool {
    matches!(
        outcome,
        CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ObservationUnavailable))
    )
}

#[test]
fn a_group_whose_every_action_is_refused_leaves_a_clean_reopen_unwritten() {
    let source = Arc::new(Parked {
        time: clock(),
        gate: Gate::default(),
    });
    let disk = RamDisk::new();
    opened(&disk, &source).close().unwrap();
    let home = opened(&disk, &source);
    let files = image(&disk);
    let (lead, slot) = parked_leader(&home, &source);
    let follower = enqueue(&home, observing(&home, &slot, "follower"));
    slot.advance(2).unwrap();
    source.gate.release();
    assert!(unavailable(lead.finish("refused leader")));
    assert!(unavailable(follower.finish("refused follower")));
    assert_eq!(home.media_counters().writes, 0);
    assert!(image(&disk) == files, "a refused group changed a file");
    for refused in ["leader", "follower"] {
        assert!(!home.blobs().contains(blob_of(refused)).unwrap());
    }
}

#[test]
fn only_the_admitted_actions_of_a_group_store_their_derived_blobs() {
    let source = Arc::new(Parked {
        time: clock(),
        gate: Gate::default(),
    });
    let disk = RamDisk::new();
    opened(&disk, &source).close().unwrap();
    let home = opened(&disk, &source);
    let head = home.branch_head(MAIN).unwrap();
    let (lead, slot) = parked_leader(&home, &source);
    let mut admitted = home.begin(MAIN, None).unwrap();
    let node = name(&mut admitted, "admitted");
    let admitted = enqueue(&home, admitted);
    // Fenced on the head the admitted action ahead of it moves.
    let mut fenced = home.begin(MAIN, None).unwrap();
    fenced.expect_head(&head).unwrap();
    name(&mut fenced, "fenced");
    let fenced = enqueue(&home, fenced);
    slot.advance(2).unwrap();
    source.gate.release();
    assert!(unavailable(lead.finish("refused leader")));
    admitted.finish("admitted action").into_result().unwrap();
    assert!(matches!(
        fenced.finish("fenced action"),
        CommitOutcome::ProvenNoEffect(Error::HeadMoved { .. })
    ));
    drop(home);
    disk.crash();
    let home = opened(&disk, &source);
    assert!(home.blobs().contains(blob_of("admitted")).unwrap());
    for refused in ["leader", "fenced"] {
        assert!(!home.blobs().contains(blob_of(refused)).unwrap());
    }
    let mut tx = home.begin(MAIN, None).unwrap();
    assert!(tx
        .get(node, crate::suite::fixture::LENGTH)
        .unwrap()
        .is_some());
}

#[test]
fn cancellation_under_the_writer_precedes_the_first_blob_sync() {
    use std::num::NonZeroU64;
    use worth_exec::{CancellationSource, ExecutionBudget, ExecutionStop};

    let source = Arc::new(Parked {
        time: clock(),
        gate: Gate::default(),
    });
    let disk = RamDisk::new();
    opened(&disk, &source).close().unwrap();
    let home = opened(&disk, &source);
    let files = image(&disk);
    let slot = Arc::new(ObservationRevision::new("bearing", principal(3), 1));
    let mut tx = observing(&home, &slot, "stopped");
    let stop = CancellationSource::new();
    tx.limit_settlement(
        ExecutionBudget::bounded(NonZeroU64::MAX, NonZeroU64::MAX),
        stop.token(),
    );
    let owner = home.clone();
    source.gate.arm();
    let commit = spawn(move || owner.commit(tx));
    source.gate.await_parked();
    stop.cancel();
    source.gate.release();
    let error = commit.finish("cancelled writer").into_result().unwrap_err();
    assert_eq!(
        error.interruption(),
        Some(Stop::Execution(ExecutionStop::Cancelled))
    );
    assert_eq!(home.media_counters().writes, 0);
    assert!(image(&disk) == files);
    assert!(!home.blobs().contains(blob_of("stopped")).unwrap());
    home.commit(observing(&home, &slot, "stopped"))
        .into_result()
        .unwrap();
    assert!(home.blobs().contains(blob_of("stopped")).unwrap());
}
