//! The same principal switching branch is seen at once: the dock captures
//! again on the new branch and forgets the Data picks of the old one, while
//! the Home-wide Transaction Waterfall stays.
use worth_devtools::DevToolsState;

use super::board::Board;
use super::{captured, field, keys, serving, text};

#[test]
fn switching_branch_for_the_same_principal_recaptures_and_forgets_branch_picks() {
    let board = Board::open("branch-switch");
    let main = board.main();
    let side = board.cut(main, "side");
    let mut state = DevToolsState::default();
    let owner = board.owner();
    state.select_entity("Task");
    state.refresh(&board.home, &owner);
    board.relabel(side, "UX-1", "side-label");
    board.relabel(main, "UX-1", "main-label");
    state.refresh(&board.home, &owner);
    let basis = captured(&state).data.basis.clone().expect("pinned").expect("read");
    let shown = keys(&state);
    let (first, last) = (shown.first().cloned(), shown.last().cloned().expect("tasks"));
    assert_ne!(first.as_ref(), Some(&last), "the board shows several tasks");
    state.focus_record("Task", &last);
    state.time_travel(basis);
    state.refresh(&board.home, &owner);
    assert!(captured(&state).data.as_of.is_some(), "main is read as of a commit");
    let transactions = state.waterfall().len();
    assert_eq!(transactions, 2, "both relabels are in the waterfall");

    let on_side = board.owner().on_branch(side);
    assert!(state.needs_refresh(&on_side), "a branch switch needs a fresh capture");
    state.refresh(&board.home, &on_side);

    assert!(!state.needs_refresh(&on_side), "the refresh settles on the new branch");
    let views = captured(&state);
    assert_eq!(views.data.as_of, None, "the time-travel commit of main is forgotten");
    let centre = views.data.neighborhood.clone().expect("a centre").expect("shown").key;
    assert_eq!(Some(centre), first, "the focus on main's record fell back to the first row");
    assert_eq!(field(&state, "UX-1", "Label"), Some(text("side-label")), "Data reads the side branch");
    assert_eq!(serving(&state), "side", "the DAG follows the side branch");
    assert_eq!(state.waterfall().len(), transactions, "the Home-wide waterfall stays");
}
