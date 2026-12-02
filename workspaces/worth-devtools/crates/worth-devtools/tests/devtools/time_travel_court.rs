//! Reading as of a recorded commit shows the board as it was then.
use worth_devtools::DevToolsState;

use super::board::Board;
use super::{captured, field, text};

#[test]
fn inspecting_as_of_an_earlier_commit_shows_the_label_it_had_then() {
    let board = Board::open("time-travel");
    let owner = board.owner();
    let mut state = DevToolsState::default();
    state.refresh(&board.home, &owner);
    state.select_entity("Task");
    board.relabel(board.main(), "UX-1", "first");
    state.refresh(&board.home, &owner);
    let earlier = captured(&state).data.basis.clone().expect("a snapshot was pinned");
    let earlier = earlier.expect("the live snapshot is read");
    board.relabel(board.main(), "UX-1", "second");

    state.time_travel(earlier);
    state.refresh(&board.home, &owner);
    assert_eq!(captured(&state).data.as_of, Some(earlier));
    assert_eq!(field(&state, "UX-1", "Label"), Some(text("first")));

    state.return_to_live();
    state.refresh(&board.home, &owner);
    assert_eq!(captured(&state).data.as_of, None);
    assert_eq!(field(&state, "UX-1", "Label"), Some(text("second")));
}
