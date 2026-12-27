//! A reader of one lane of durable work can tell a publication that moved
//! it from every other.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use worth_authz::Ability;
use worth_home::WorkLaneMask;
use worth_relational::MAIN;
use worth_value::{Timestamp, Value};

use super::fixture::{admit, home, labelled, principal, SCOPE};

#[test]
fn a_publication_names_the_lanes_it_moved_and_wakes_once_until_they_are_taken() {
    let home = home();
    let subject = labelled(&home, "subject", 0);
    let actor = principal(1);
    admit(&home, actor, SCOPE, &[Ability::Read, Ability::Write]);
    home.act(MAIN, |tx| tx.set_principal(subject, true))
        .unwrap();
    let lanes = home.work_revisions();
    let wakes = Arc::new(AtomicUsize::new(0));
    let seen = wakes.clone();
    lanes
        .listen(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
    for rank in 1..=3 {
        labelled(&home, &format!("row {rank}"), rank);
    }
    home.act(MAIN, |tx| {
        tx.write_program_record("worth.record.job", b"job", Some(vec![Value::UInt(1)]))
    })
    .unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    let moved = WorkLaneMask::take(&lanes).unwrap();
    assert!(moved.intersects(WorkLaneMask::LOG));
    assert!(!moved.intersects(WorkLaneMask::HOME_WORK));

    let later = Timestamp::from_unix_micros(i64::MAX);
    home.act(MAIN, |tx| {
        tx.write_expiring_program_record("worth.record.job", b"job", Vec::new(), later)
    })
    .unwrap();
    let moved = WorkLaneMask::take(&lanes).unwrap();
    assert!(moved.intersects(WorkLaneMask::EXPIRIES));
    assert!(!moved.intersects(WorkLaneMask::LEASES.union(WorkLaneMask::EFFECTS)));

    let mut tx = home.begin(MAIN, Some(actor.into())).unwrap();
    home.acquire_lease(&mut tx, subject, actor, None, Duration::from_secs(1))
        .unwrap();
    home.commit(tx).into_result().unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 3);
    let moved = WorkLaneMask::take(&lanes).unwrap();
    assert!(moved.intersects(WorkLaneMask::LEASES));
    assert!(!moved.intersects(WorkLaneMask::EFFECTS.union(WorkLaneMask::SCHEDULES)));
    assert_eq!(
        WorkLaneMask::take(&lanes).unwrap(),
        WorkLaneMask::default(),
        "taken"
    );
}

#[test]
fn a_reader_that_fell_behind_takes_every_lane() {
    let home = home();
    let lanes = home.work_revisions();
    for rank in 0..40 {
        labelled(&home, &format!("row {rank}"), rank);
    }
    let moved = WorkLaneMask::take(&lanes).unwrap();
    for lane in [
        WorkLaneMask::SCHEDULES,
        WorkLaneMask::EFFECTS,
        WorkLaneMask::LEASES,
        WorkLaneMask::EXPIRIES,
        WorkLaneMask::LOG,
    ] {
        assert!(moved.intersects(lane), "{lane:?}");
    }
}
