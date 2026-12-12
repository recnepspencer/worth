//! Reentry and unwind at opposite sides of the publication boundary.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use super::*;
use crate::suite::fixture::{home, on};
use worth_id::HomeId;
use worth_relational::{no_note, DurabilityPolicy, HomeConfig};
use worth_value::{ManualClock, MonotonicInstant};

#[test]
fn posture_callback_can_commit_to_a_durable_fork_or_the_same_branch() {
    let home = home();
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
        .unwrap();
    for (branch, slot) in [(fork, 70), (MAIN, 71)] {
        let watch = home.watch_posture();
        let id = Arc::new(Mutex::new(None));
        let record = id.clone();
        let owner = home.clone();
        watch
            .on_dirty(move || {
                let created = on(&owner, branch, "from the callback");
                *record.lock().unwrap() = Some(created);
            })
            .unwrap();
        let owner = home.clone();
        spawn(move || owner.act(MAIN, |tx| tx.set_principal(principal(slot), true)))
            .finish("nested durable commit")
            .unwrap();
        let created = id.lock().unwrap().unwrap();
        assert!(home.begin(branch, None).unwrap().exists(created).unwrap());
    }
}

#[test]
fn a_panicking_callback_cannot_revoke_a_followers_durable_receipt() {
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&RamDisk::new(), Gated::Manifest, &gate);
    let home = Home::open_shared(media, schema(), config(&clock()))
        .unwrap()
        .0;
    let subject = fixture(&home)[0];
    // A renewal parks the current leader without changing authorization.
    let tx = renewal(&home, subject);
    let owner = home.clone();
    gate.arm();
    let lead = spawn(move || owner.commit(tx, None));
    gate.await_parked();
    let watch = home.watch_posture();
    watch.on_dirty(|| panic!("subscriber failed")).unwrap();
    let mut tx = home.begin(MAIN, None).unwrap();
    tx.set_principal(principal(93), true).unwrap();
    let owner = home.clone();
    let mut next =
        spawn(move || catch_unwind(AssertUnwindSafe(|| owner.commit(tx, None))).is_err());
    await_admission(&home, 0, &mut next);
    let mut tx = home.begin(MAIN, None).unwrap();
    let created = label(&mut tx, "follower", 1);
    let follower = enqueue(&home, tx);
    gate.release();
    let start = lead.finish("renewal").into_result().unwrap().lsn();
    assert!(next.finish("panicking watcher"));
    let receipt = follower.finish("follower").into_result().unwrap();
    assert_eq!(receipt.lsn(), start + 2);
    assert!(home.begin(MAIN, None).unwrap().exists(created).unwrap());
    drop(watch);
    on(&home, MAIN, "next");
}

struct Interrupt {
    time: Arc<ManualClock>,
    gate: Gate,
    armed: AtomicBool,
}

impl Clock for Interrupt {
    fn monotonic(&self) -> MonotonicInstant {
        self.time.monotonic()
    }

    fn wall(&self) -> Result<Timestamp, worth_value::Error> {
        if self.armed.swap(false, Ordering::SeqCst) {
            self.gate.pass();
            panic!("clock interrupted the decision");
        }
        self.time.wall()
    }
}

#[test]
fn unwinding_during_preparation_hands_leadership_to_waiters() {
    let clock = Arc::new(Interrupt {
        time: clock(),
        gate: Gate::default(),
        armed: AtomicBool::new(false),
    });
    let config = HomeConfig::new(HomeId::from_bytes([9; 16]), clock.clone());
    let home = Home::open(RamMedia::new(&RamDisk::new()), schema(), config)
        .unwrap()
        .0;
    let start = home.store().last_lsn().get();
    let mut tx = home.begin(MAIN, None).unwrap();
    let interrupted = label(&mut tx, "interrupted", 0);
    let owner = home.clone();
    clock.gate.arm();
    clock.armed.store(true, Ordering::SeqCst);
    let lead = spawn(move || catch_unwind(AssertUnwindSafe(|| owner.commit(tx, None))).is_err());
    clock.gate.await_parked();
    let followers = ["first", "second"].map(|name| {
        let mut tx = home.begin(MAIN, None).unwrap();
        label(&mut tx, name, 1);
        enqueue(&home, tx)
    });
    clock.gate.release();
    assert!(lead.finish("panicking leader"));
    for (i, follower) in followers.into_iter().enumerate() {
        assert_eq!(
            follower.finish("follower").into_result().unwrap().lsn(),
            start + i as u64 + 1
        );
    }
    assert!(!home.begin(MAIN, None).unwrap().exists(interrupted).unwrap());
    on(&home, MAIN, "after unwind");
}
