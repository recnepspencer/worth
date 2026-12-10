//! A reopened home is the home that was durably written: the WAL replays
//! through the live apply, checkpoints load without producers, memory-only
//! gestures do not outlive a crash, and every open is a new incarnation.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_relational::{no_note, DurabilityPolicy, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

use super::fixture::{clock, label, labelled, open, schema, schema_with, LENGTH};

#[test]
fn durable_commits_survive_a_crash_and_reopen_bit_identically() {
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    let node = labelled(&home, "kept", 4);
    let head = home.branch(MAIN).unwrap().head();
    disk.crash();
    drop(home);
    let reopened = open(&disk, schema(), &clock);
    assert_eq!(reopened.branch(MAIN).unwrap().head(), head);
    assert_eq!(
        reopened
            .begin(MAIN, None)
            .unwrap()
            .get(node, LENGTH)
            .unwrap(),
        Some(vec![Value::Int(4)])
    );
}

#[test]
fn a_checkpointed_home_reopens_from_its_image_and_later_records() {
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    let early = labelled(&home, "early", 1);
    home.checkpoint().unwrap();
    let late = labelled(&home, "late", 2);
    let head = home.branch(MAIN).unwrap().head();
    drop(home);
    let (reopened, report) = worth_relational::Home::open(
        worth_store::RamMedia::new(&disk),
        schema(),
        super::fixture::config(&clock),
    )
    .unwrap();
    assert!(report.from_checkpoint);
    assert_eq!(reopened.branch(MAIN).unwrap().head(), head);
    let mut tx = reopened.begin(MAIN, None).unwrap();
    assert!(tx.exists(early).unwrap() && tx.exists(late).unwrap());
}

#[test]
fn a_healthy_reopen_calls_no_producer() {
    let (disk, clock) = (RamDisk::new(), clock());
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let home = open(
        &disk,
        schema_with(move |_, _| {
            counted.fetch_add(1, Ordering::SeqCst);
        }),
        &clock,
    );
    labelled(&home, "derived", 1);
    home.checkpoint().unwrap();
    labelled(&home, "after", 1);
    let before = calls.load(Ordering::SeqCst);
    drop(home);
    let counted = calls.clone();
    let reopened = open(
        &disk,
        schema_with(move |_, _| {
            counted.fetch_add(1, Ordering::SeqCst);
        }),
        &clock,
    );
    assert_eq!(calls.load(Ordering::SeqCst), before);
    assert_eq!(reopened.branches().unwrap().len(), 1);
}

#[test]
fn memory_only_gesture_work_does_not_outlive_a_crash() {
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    labelled(&home, "durable", 1);
    let gesture = home.begin_gesture(MAIN).unwrap();
    home.act(gesture, |tx| Ok(label(tx, "dragging", 1)))
        .unwrap();
    disk.crash();
    drop(home);
    let reopened = open(&disk, schema(), &clock);
    assert!(reopened.branch(gesture).is_err());
    assert_eq!(reopened.branch(MAIN).unwrap().gesture(), None);
}

#[test]
fn every_open_runs_as_a_newer_incarnation_and_epoch() {
    let (disk, clock) = (RamDisk::new(), clock());
    let config = super::fixture::config(&clock);
    let (first, one) =
        worth_relational::Home::open(worth_store::RamMedia::new(&disk), schema(), config.clone())
            .unwrap();
    first
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
        .unwrap();
    drop(first);
    let (_, two) =
        worth_relational::Home::open(worth_store::RamMedia::new(&disk), schema(), config).unwrap();
    assert!(two.incarnation > one.incarnation);
    assert!(two.epoch > one.epoch);
}
