//! Cursor and single-step allocation growth at 100 and 1,000 commits.
use std::time::Instant;

use super::*;
use crate::cost::measure;

/// Allocations of a cursor read, an undo and a redo at the tip of `history`
/// commits, on a Memory Home (`path` None) or a Directory Home.
fn step_work(history: usize, path: Option<PathBuf>) -> [usize; 3] {
    let started = Instant::now();
    let desk = Desk::open(path);
    for edit in 0..history {
        desk.labelled(&format!("Edit {edit}"), "bolt", Edit::Receive(1));
    }
    let seeded = started.elapsed();
    // Warm the session's caches once, so each measure counts a step only.
    let warm = desk.undone();
    desk.redo(warm.current_head).expect("redo warms");
    let session = desk.session();
    let undo = session.undo();
    let mut cursor = None;
    let (read, _) = measure(|| cursor = Some(undo.cursor().expect("cursor")));
    let head = cursor.expect("measured").head;
    let mut moved = None;
    let (undone, _) = measure(|| moved = Some(undo.undo(head).expect("undo")));
    let back = moved.expect("measured").current_head;
    let (redone, _) = measure(|| drop(undo.redo(back).expect("redo")));
    assert_eq!(desk.on_hand("bolt"), 100 + history as i64);
    if desk.durable() {
        let before_checkpoint = Instant::now();
        desk.compact();
        let checkpoint = before_checkpoint.elapsed();
        let before_reopen = Instant::now();
        let reopened = desk.reopened();
        assert_eq!(reopened.on_hand("bolt"), 100 + history as i64);
        assert!(!reopened.cursor().can_redo);
        eprintln!(
            "Directory {history} commits in {seeded:?}, checkpoint and reclaim {checkpoint:?}, close and reopen {elapsed:?}",
            elapsed = before_reopen.elapsed(),
        );
    }
    [read, undone, redone]
}

fn costs_the_same(medium: &str, short: [usize; 3], long: [usize; 3]) {
    let cases = ["cursor", "undo", "redo"]
        .into_iter()
        .zip(short.into_iter().zip(long));
    let mut scaled = false;
    for (name, (short, long)) in cases {
        let ratio = long as f64 / short as f64;
        eprintln!("{medium} {name}: {short} / {long} allocations ({ratio:.3}x)");
        scaled |= ratio > 1.1;
    }
    assert!(!scaled, "{medium} step allocations grew by more than 10%");
}

#[test]
fn a_step_costs_the_same_after_a_hundred_or_a_thousand_commits() {
    costs_the_same("Memory", step_work(100, None), step_work(1_000, None));
}

#[test]
fn a_directory_step_costs_the_same_after_a_hundred_or_a_thousand_commits() {
    let short = step_work(100, Some(home_path("scaling-100")));
    let long = step_work(1_000, Some(home_path("scaling-1000")));
    costs_the_same("Directory", short, long);
}
