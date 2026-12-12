use super::*;
use std::sync::{mpsc, Barrier};
use std::thread;
use worth_query_host::MAIN;

#[test]
fn lowest_pin_stall_does_not_delay_election_reads_or_appends() {
    let (release, wait) = mpsc::channel::<()>();
    let wait = Mutex::new(wait);
    let (entered, stall) = mpsc::channel();
    let world = World::network(None, move |i, j| {
        if (i, j) == (1, 0) {
            let _entered = entered.send(());
            let _ = wait.lock().unwrap().recv_timeout(Duration::from_secs(5));
            false
        } else {
            true
        }
    });
    world.nodes[0].synchronize().unwrap();
    thread::scope(|s| {
        let (done, result) = mpsc::channel();
        let world = &world;
        s.spawn(move || {
            world.elect(1);
            let b = &world.nodes[1];
            let actor = enroll(&b.leader().unwrap(), "writer");
            b.session(actor).unwrap().pin().unwrap();
            done.send(()).unwrap();
        });
        stall.recv_timeout(Duration::from_secs(3)).unwrap();
        let majority = result.recv_timeout(Duration::from_millis(1500));
        drop(release);
        majority.unwrap();
    });
}

fn together(f: impl Fn(usize) + Sync) {
    let start = Barrier::new(8);
    thread::scope(|s| {
        for i in 0..8 {
            let (start, f) = (&start, &f);
            s.spawn(move || {
                start.wait();
                f(i);
            });
        }
    });
}

#[test]
fn independent_writers_queue_for_the_same_proposal_slot() {
    let world = World::new();
    let a = &world.nodes[0];
    let home = a.leader().unwrap();
    let before = a.status().unwrap().store.committed.lsn;
    together(|i| {
        home.governance()
            .register_principal(format!("actor-{i}").as_bytes())
            .unwrap();
    });
    assert_eq!(a.status().unwrap().store.committed.lsn, before + 8);
}

#[test]
fn concurrent_readers_and_writers_share_one_expired_clock_reservation() {
    let world = World::new();
    let a = &world.nodes[0];
    let actor = enroll(&a.leader().unwrap(), "reader");
    let session = a.session(actor).unwrap();
    let before = a.status().unwrap().store.committed.lsn;
    world.clocks[0].advance(Duration::from_secs(15)).unwrap();
    together(|i| {
        if i % 2 == 0 {
            session.pin().unwrap();
        } else {
            a.leader()
                .unwrap()
                .governance()
                .register_principal(format!("writer-{i}").as_bytes())
                .unwrap();
        }
    });
    // Four independent principal changes and a single clock renewal.
    assert_eq!(a.status().unwrap().store.committed.lsn, before + 5);
}

#[test]
fn pin_rounds_survive_overlapping_action_commits() {
    let world = World::new();
    let a = &world.nodes[0];
    let actor = enroll(&a.leader().unwrap(), "reader");
    let session = a.session(actor).unwrap();
    together(|i| {
        for _ in 0..16 {
            if i == 0 {
                ticket(&session);
            } else {
                session.pin().unwrap();
            }
        }
    });
}

#[test]
fn protection_requires_current_leadership() {
    let world = World::new();
    let old = world.nodes[0].leader().unwrap();
    old.governance().protection(MAIN).unwrap();
    world.nodes[0].synchronize().unwrap();
    world.elect(1);
    assert!(old.governance().protection(MAIN).is_err());
}

#[test]
fn ceiling_overflow_after_election_relinquishes_the_role() {
    let overflow = Arc::new(ManualClock::new(
        worth_query_host::Timestamp::from_unix_micros(i64::MAX),
    ));
    let world = World::configured(None, |_, _| true, [clock(), overflow, clock()]);
    world.nodes[0].synchronize().unwrap();
    let b = &world.nodes[1];
    assert!(b.campaign().is_err());
    assert!(!b.status().unwrap().store.leader);
}
