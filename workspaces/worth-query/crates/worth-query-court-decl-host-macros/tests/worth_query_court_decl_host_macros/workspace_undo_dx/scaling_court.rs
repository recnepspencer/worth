//! Row 10: a step's work does not grow with the history behind it, and a
//! retiring Home closes a live undo watch without waiting on it.
use worth_query_host::facade::undo::UndoWatchEvent;
use worth_query_host::facade::{WorthQueryHomeRetirement, DEFAULT_HOST_EXECUTION_POLICY};

use super::*;
use crate::cost::measure;

/// Allocations of a cursor read, an undo and a redo at the tip of `history`
/// commits, on a Memory Home (`path` None) or a Directory Home.
fn step_work(history: usize, path: Option<PathBuf>) -> [usize; 3] {
    let desk = Desk::open(path);
    for edit in 0..history {
        desk.labelled(&format!("Edit {edit}"), "bolt", Edit::Receive(1));
    }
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
    [read, undone, redone]
}

fn costs_the_same(medium: &str, short: [usize; 3], long: [usize; 3]) {
    for (name, (short, long)) in ["cursor", "undo", "redo"]
        .iter()
        .zip(short.into_iter().zip(long))
    {
        let ratio = long as f64 / short as f64;
        assert!(
            ratio <= 1.1,
            "{medium} {name}: {short} allocations at 100 commits, {long} at 1000 ({ratio:.3}x)"
        );
    }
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

#[test]
fn a_retiring_home_closes_a_live_undo_watch() {
    on_each_medium("retire", |desk| {
        desk.labelled("Receive", "bolt", Edit::Receive(1));
        let session = desk.session().into_owned();
        let mut watch = session.undo().watch().expect("the watch opens");
        let Desk { home, .. } = desk;
        WorthQueryHomeRetirement::new(home)
            .try_retire(DEFAULT_HOST_EXECUTION_POLICY)
            .map_err(|(_, stop)| stop)
            .expect("the Home retires with the watch open");
        assert_eq!(watch.try_recv(), Some(UndoWatchEvent::Closed));
        assert_eq!(watch.try_recv(), None, "nothing follows Closed");
        assert!(matches!(
            session.undo().cursor(),
            Err(UndoDenial::HomeClosed)
        ));
    });
}
