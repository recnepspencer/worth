//! A clean reopen logs its deferred incarnation with the first batch that
//! logs anything. That record shares the batch's record and change caps.
use super::*;
use crate::suite::fixture::NODE;
use worth_home::HomeConfig;
use worth_id::HomeId;
use worth_relational::Schema;
use worth_store::BatchingPolicy;
use worth_value::{ManualClock, MonotonicInstant};

/// Parks the first wall sample after arming.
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

fn created(home: &Home) -> Tx {
    let mut tx = home.begin(MAIN, None).unwrap();
    tx.create(NODE, 0, SCOPE).unwrap();
    tx
}

#[test]
fn a_full_group_behind_a_refused_first_action_logs_with_the_deferred_incarnation() {
    let source = Arc::new(Parked {
        time: clock(),
        gate: Gate::default(),
    });
    let disk = RamDisk::new();
    let open = || {
        let cfg = HomeConfig::new(HomeId::from_bytes([9; 16]), source.clone());
        // One row per create: a group of creates fills the change cap.
        let table = Schema::builder().table(NODE).build().unwrap();
        Home::open(RamMedia::new(&disk), table, cfg).unwrap()
    };
    open().0.close().unwrap();
    let (home, report) = open();
    assert!(!report.writer_active);
    let start = home.last_lsn().get();
    // An actorless delta's only sample is after splice, under the writer.
    let mut leader = created(&home);
    let slot = Arc::new(ObservationRevision::new("bearing", principal(3), 1));
    leader
        .require_observation(&slot, Timestamp::from_unix_micros(6_000_000))
        .unwrap();
    source.gate.arm();
    let owner = home.clone();
    let lead = spawn(move || owner.commit(leader));
    source.gate.await_parked();
    let workers: Vec<_> = (0..BatchingPolicy::default().max_batch_records())
        .map(|_| enqueue(&home, created(&home)))
        .collect();
    assert_eq!(
        home.queued_commits(),
        BatchingPolicy::default().max_batch_records()
    );
    // The observation expires before the leader's sample: it logs nothing.
    source.time.advance(Duration::from_secs(5)).unwrap();
    source.gate.release();
    assert!(matches!(
        lead.finish("refused leader"),
        CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ObservationUnavailable))
    ));
    for (i, worker) in workers.into_iter().enumerate() {
        let receipt = worker.finish("queued action").into_result().unwrap();
        // The incarnation takes the first LSN, ahead of the whole group.
        assert_eq!(receipt.lsn(), start + 2 + i as u64);
        assert_eq!(receipt.stamp().epoch().get(), report.epoch);
    }
    assert_eq!(home.last_lsn().get(), start + 1 + 256);
}
