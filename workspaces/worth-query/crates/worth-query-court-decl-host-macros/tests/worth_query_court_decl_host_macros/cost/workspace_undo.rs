//! Workspace navigation work at 100 and 1,000 commits.
use std::num::NonZeroU64;
use std::time::Instant;

use super::*;
use crate::cost::measure;
use worth_query_host::facade::storage::MediaCounterObserver;
use worth_query_host::facade::undo::{UndoWatch, UndoWatchEvent};
use worth_query_host::facade::{
    WorthQueryApplicationHome, WorthQueryApplicationHomeCheckpointLimits, WorthQueryHomeRetirement,
    WorthQueryMaintenanceExecutionMode, DEFAULT_HOST_EXECUTION_POLICY,
};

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

fn open_directory_at_explicit_checkpoint_cadence(
    path: PathBuf,
    clock: WorthQueryAdmissionClock,
) -> Desk {
    let nonzero = |limit| NonZeroU64::new(limit).expect("finite checkpoint threshold");
    // Both samples take an explicit checkpoint below. Run automatic upkeep
    // on the caller so the Home-wide counter cannot attribute background
    // inspection reads to another measured step.
    let limits = WorthQueryApplicationHomeCheckpointLimits::new(nonzero(1 << 16), nonzero(1 << 30))
        .with_wal_bytes(nonzero(4 << 30))
        .with_maintenance_mode(WorthQueryMaintenanceExecutionMode::SynchronousOnCommit);
    let config = program::config::<StockProgram>(&clock, 0).with_checkpoint_limits(limits);
    let home =
        WorthQueryApplicationHome::open_directory(&path, config).expect("scaling Home opens");
    Desk {
        home,
        clock,
        path: Some(path),
    }
}

fn step_work(history: usize, path: Option<PathBuf>) -> [StepWork; 3] {
    let started = Instant::now();
    let desk = match path {
        Some(path) => {
            open_directory_at_explicit_checkpoint_cadence(path, WorthQueryAdmissionClock::system())
        }
        None => Desk::open(None),
    };
    for edit in 0..history {
        desk.labelled(&format!("Edit {edit}"), "bolt", Edit::Receive(1));
    }
    let seeded = started.elapsed();
    let desk = if desk.durable() {
        // Compare equal physical states, with the extra authored history
        // behind a completed checkpoint in each Home.
        let before_checkpoint = Instant::now();
        desk.compact();
        let checkpoint = before_checkpoint.elapsed();
        let before_reopen = Instant::now();
        let path = desk.path.expect("the measured Home is durable");
        desk.home
            .close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .expect("the scaling Home closes");
        let reopened = open_directory_at_explicit_checkpoint_cadence(path, desk.clock);
        assert_eq!(reopened.on_hand("bolt"), 100 + history as i64);
        assert!(!reopened.cursor().can_redo);
        eprintln!(
            "Directory {history} commits in {seeded:?}, checkpoint and reclaim {checkpoint:?}, close and reopen {elapsed:?}",
            elapsed = before_reopen.elapsed(),
        );
        reopened
    } else {
        desk
    };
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
    retire(desk);
    assert_watch_closed(&mut watch);
    [read, undone, redone]
}

fn retire(desk: Desk) {
    WorthQueryHomeRetirement::new(desk.home)
        .try_retire(DEFAULT_HOST_EXECUTION_POLICY)
        .map_err(|(_, stop)| stop)
        .expect("the Home retires with a live watch");
}

fn assert_watch_closed(watch: &mut UndoWatch<'_>) {
    assert_eq!(watch.try_recv(), Some(UndoWatchEvent::Closed));
    assert_eq!(watch.try_recv(), None, "Closed is the final event");
}

fn costs_the_same(metric: &str, short: [u64; 3], long: [u64; 3]) -> bool {
    let cases = ["cursor", "undo", "redo"]
        .into_iter()
        .zip(short.into_iter().zip(long));
    let mut scaled = false;
    for (name, (short, long)) in cases {
        eprintln!("{name}: {short} / {long} {metric} at 100 / 1000 commits");
        scaled |= long * 5 > short * 6;
    }
    !scaled
}

#[test]
fn a_step_costs_the_same_after_a_hundred_or_a_thousand_commits() {
    assert!(
        costs_the_same(
            "Memory allocations",
            step_work(100, None).map(|work| work.allocations),
            step_work(1_000, None).map(|work| work.allocations),
        ),
        "Memory allocations grew by more than 20%"
    );
}

#[test]
fn a_directory_step_costs_the_same_after_a_hundred_or_a_thousand_commits() {
    let short = step_work(100, Some(home_path("scaling-100")));
    let long = step_work(1_000, Some(home_path("scaling-1000")));
    let reads_flat = costs_the_same(
        "Directory positioned reads",
        short.map(|work| work.reads),
        long.map(|work| work.reads),
    );
    let allocations_flat = costs_the_same(
        "Directory allocations",
        short.map(|work| work.allocations),
        long.map(|work| work.allocations),
    );
    assert!(reads_flat, "Directory reads grew by more than 20%");
    assert!(
        allocations_flat,
        "Directory allocations grew by more than 20%"
    );
}
