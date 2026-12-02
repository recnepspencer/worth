//! A plain `session.run` wakes the dock through its push subscriptions.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_devtools::capture::transactions::kind_text;
use worth_devtools::DevToolsState;

use super::board::Board;
use super::eventually;

#[test]
fn a_plain_session_run_marks_the_dock_dirty_and_wakes_the_app() {
    let board = Board::open("wake");
    let wakes = Arc::new(AtomicUsize::new(0));
    let woken = Arc::clone(&wakes);
    let mut state = DevToolsState::default();
    state.attach(&board.home, move || {
        woken.fetch_add(1, Ordering::SeqCst);
    });
    let owner = board.owner();
    state.refresh(&board.home, &owner);
    assert!(!state.needs_refresh(&owner), "a refresh settles the dock");
    let before = wakes.load(Ordering::SeqCst);

    board.relabel(board.main(), "UX-1", "woken");

    assert!(eventually(|| state.is_dirty()), "the commit marks the dock dirty");
    assert!(eventually(|| wakes.load(Ordering::SeqCst) > before), "the commit wakes the app");
    assert!(state.needs_refresh(&owner));
    state.refresh(&board.home, &owner);
    let kinds: Vec<_> = state.waterfall().events().map(|event| kind_text(event.kind)).collect();
    assert_eq!(kinds, ["Action"], "the tap reported the relabel");
}
