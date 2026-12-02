//! Workspace navigation work at 100 and 1,000 commits.
use std::time::Instant;

use super::*;
use crate::cost::measure;
use worth_query_host::facade::storage::MediaCounterObserver;
use worth_query_host::facade::undo::{UndoWatch, UndoWatchEvent};
use worth_query_host::facade::{WorthQueryHomeRetirement, DEFAULT_HOST_EXECUTION_POLICY};

#[derive(Clone, Copy)]
struct StepWork {
    allocations: u64,
    reads: u64,
}

fn measure_step<T>(
    media: Option<&MediaCounterObserver>,
    body: impl FnOnce() -> T,
) -> (T, StepWork) {
    let reads = || media.map_or(0, |media| media.snapshot().positioned_read_attempts());
    let before = reads();
    let mut result = None;
    let (calls, _) = measure(|| result = Some(body()));
    (
        result.expect("measured operation ran"),
        StepWork {
            allocations: calls as u64,
            reads: reads() - before,
        },
    )
}

fn step_work(history: usize, path: Option<PathBuf>) -> [StepWork; 3] {
    let started = Instant::now();
    let desk = Desk::open(path);
    for edit in 0..history {
        desk.labelled(&format!("Edit {edit}"), "bolt", Edit::Receive(1));
    }
    let seeded = started.elapsed();
    // Warm the branch once. Keep the watch live during each measured step.
    let warm = desk.undone();
    desk.redo(warm.current_head).expect("redo warms");
    let session = desk.session().into_owned();
    let undo = session.undo();
    let mut watch = undo.watch().expect("live workspace watch");
    let metrics = desk.home.storage().media_counter_observer();
    let media = metrics.as_ref();
    let (cursor, read) = measure_step(media, || undo.cursor().expect("cursor"));
    let (back, undone) = measure_step(media, || undo.undo(cursor.head).expect("undo"));
    let (_, redone) = measure_step(media, || undo.redo(back.current_head).expect("redo"));
    assert_eq!(desk.on_hand("bolt"), 100 + history as i64);
    if desk.durable() {
        let before_checkpoint = Instant::now();
        desk.compact();
        let checkpoint = before_checkpoint.elapsed();
        let before_reopen = Instant::now();
        let reopened = desk.reopened();
        assert_eq!(reopened.on_hand("bolt"), 100 + history as i64);
        assert!(!reopened.cursor().can_redo);
        let elapsed = before_reopen.elapsed();
        assert_watch_closed(&mut watch);
        let follow = reopened.session().into_owned();
        let mut watch = follow.undo().watch().expect("reopened watch");
        retire(reopened);
        assert_watch_closed(&mut watch);
        eprintln!(
            "Directory {history} commits in {seeded:?}, checkpoint and reclaim {checkpoint:?}, close and reopen {elapsed:?}"
        );
    } else {
        retire(desk);
        assert_watch_closed(&mut watch);
    }
    [read, undone, redone]
}

fn retire(desk: Desk) {
    WorthQueryHomeRetirement::new(desk.home)
        .try_retire(DEFAULT_HOST_EXECUTION_POLICY)
        .map_err(|(_, stop)| stop)
        .expect("the Home retires with a live watch");
}

fn assert_watch_closed(watch: &mut UndoWatch<'_>) {
    loop {
        match watch.try_recv() {
            Some(UndoWatchEvent::Closed) => break,
            Some(_) => {}
            None => panic!("the Home must close the watch"),
        }
    }
    assert_eq!(watch.try_recv(), None, "Closed is the final event");
}

fn costs_the_same(metric: &str, short: [u64; 3], long: [u64; 3]) {
    let cases = ["cursor", "undo", "redo"]
        .into_iter()
        .zip(short.into_iter().zip(long));
    let mut scaled = false;
    for (name, (short, long)) in cases {
        eprintln!("{name}: {short} / {long} {metric} at 100 / 1000 commits");
        scaled |= long * 5 > short * 6;
    }
    assert!(!scaled, "{metric} grew by more than 20%");
}

#[test]
fn a_step_costs_the_same_after_a_hundred_or_a_thousand_commits() {
    costs_the_same(
        "Memory allocations",
        step_work(100, None).map(|work| work.allocations),
        step_work(1_000, None).map(|work| work.allocations),
    );
}

#[test]
fn a_directory_step_costs_the_same_after_a_hundred_or_a_thousand_commits() {
    let short = step_work(100, Some(home_path("scaling-100")));
    let long = step_work(1_000, Some(home_path("scaling-1000")));
    costs_the_same(
        "Directory positioned reads",
        short.map(|work| work.reads),
        long.map(|work| work.reads),
    );
    costs_the_same(
        "Directory allocations",
        short.map(|work| work.allocations),
        long.map(|work| work.allocations),
    );
}
