//! A dock reused across Homes follows the Home it is handed: a reopened or
//! replaced Home is re-attached, its first transactions are captured, and
//! nothing read from the previous Home survives but the chrome and the
//! entity the Data tab pages through.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use spenstar_ui::egui::Context;
use worth_devtools::{DevToolsState, DevToolsTab};

use super::board::Board;
use super::ui_smoke_court::frame;
use super::{captured, eventually, field, text};

/// The owner's dock, settled on `board` after two relabels, reading as of a commit.
fn docked_on(board: &Board, wakes: &Arc<AtomicUsize>) -> DevToolsState {
    let woken = Arc::clone(wakes);
    let mut state = DevToolsState::default();
    state.open = true;
    state.tab = DevToolsTab::Transactions;
    state.attach(&board.home, move || {
        woken.fetch_add(1, Ordering::SeqCst);
    });
    let owner = board.owner();
    state.select_entity("Task");
    state.refresh(&board.home, &owner);
    board.relabel(board.main(), "UX-1", "before-reopen");
    board.relabel(board.main(), "UX-1", "again");
    state.refresh(&board.home, &owner);
    let basis = captured(&state).data.basis.clone().expect("pinned").expect("read");
    state.time_travel(basis);
    state.refresh(&board.home, &owner);
    let seqs: Vec<u64> = state.waterfall().events().map(|event| event.seq).collect();
    assert_eq!(seqs, [1, 2], "the first Home's transactions are captured");
    state
}

/// The dock has the reopened Home's first transaction, `seq = 1`, and no other.
fn captures_only_the_first_transaction(state: &DevToolsState) {
    let seqs: Vec<u64> = state.waterfall().events().map(|event| event.seq).collect();
    assert_eq!(seqs, [1], "the new Home's first transaction is captured, none of the old");
}

#[test]
fn a_reopened_directory_home_is_reattached_and_its_first_transaction_captured() {
    let wakes = Arc::new(AtomicUsize::new(0));
    let board = Board::open("reopen");
    let mut state = docked_on(&board, &wakes);
    let board = board.reopen();
    assert!(!state.is_attached_to(&board.home), "the reopened Home is another incarnation");

    let owner = board.owner();
    state.refresh(&board.home, &owner);
    assert!(state.is_attached_to(&board.home), "the refresh re-attached to the reopened Home");
    assert!(state.waterfall().is_empty(), "nothing of the first Home's waterfall survives");
    board.relabel(board.main(), "UX-1", "after-reopen");
    state.refresh(&board.home, &owner);

    assert!(state.open && state.tab == DevToolsTab::Transactions, "the chrome stays");
    captures_only_the_first_transaction(&state);
    assert_eq!(captured(&state).data.as_of, None, "the old Home's time travel is forgotten");
    assert_eq!(field(&state, "UX-1", "Label"), Some(text("after-reopen")));

    let before = wakes.load(Ordering::SeqCst);
    board.relabel(board.main(), "UX-1", "live");
    assert!(eventually(|| state.is_dirty()), "the reopened Home's commits mark the dock");
    assert!(eventually(|| wakes.load(Ordering::SeqCst) > before), "the app's wake carried over");
    state.refresh(&board.home, &owner);
    let seqs: Vec<u64> = state.waterfall().events().map(|event| event.seq).collect();
    assert_eq!(seqs, [1, 2], "the live tap follows the reopened Home");
}

#[test]
fn a_replacement_home_is_reattached_and_its_first_transaction_captured() {
    let wakes = Arc::new(AtomicUsize::new(0));
    let first = Board::open("replaced");
    let mut state = docked_on(&first, &wakes);

    let second = Board::open("replacement");
    let owner = second.owner();
    state.refresh(&second.home, &owner);
    assert!(state.is_attached_to(&second.home) && !state.is_attached_to(&first.home));
    second.relabel(second.main(), "UX-1", "replacement");
    state.refresh(&second.home, &owner);

    captures_only_the_first_transaction(&state);
    assert_eq!(field(&state, "UX-1", "Label"), Some(text("replacement")));

    state.detach();
    assert!(!state.is_attached() && state.captured().is_none() && state.waterfall().is_empty());
    assert!(state.open && state.tab == DevToolsTab::Transactions, "detaching keeps the chrome");
}

#[test]
fn the_dock_reattaches_a_reopened_home_in_its_next_frame() {
    let ctx = Context::default();
    let mut state = DevToolsState::default();
    state.open = true;
    let board = Board::open("dock-reopen");
    let owner = board.owner();
    frame(&ctx, |ui| worth_devtools::dock(ui, &board.home, &owner, &mut state));
    board.relabel(board.main(), "UX-1", "before-reopen");
    assert!(eventually(|| state.is_dirty()), "the first Home's commit wakes the dock");
    frame(&ctx, |ui| worth_devtools::dock(ui, &board.home, &owner, &mut state));
    assert_eq!(state.waterfall().len(), 1, "the first Home's relabel is captured");
    drop(owner);

    let board = board.reopen();
    let owner = board.owner();
    frame(&ctx, |ui| worth_devtools::dock(ui, &board.home, &owner, &mut state));
    assert!(state.is_attached_to(&board.home), "the frame re-attached to the reopened Home");
    board.relabel(board.main(), "UX-1", "after-reopen");
    assert!(eventually(|| state.is_dirty()), "the reopened Home's commit wakes the dock");
    frame(&ctx, |ui| worth_devtools::dock(ui, &board.home, &owner, &mut state));
    captures_only_the_first_transaction(&state);
}
