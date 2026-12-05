//! S8: a principal change forgets every view and pick of the previous one,
//! and a principal without whole-product read authority is shown no branch,
//! transaction, journal or undisclosed column.
use worth_devtools::capture::BranchesView;
use worth_devtools::DevToolsState;

use super::board::{Board, SECRET_TASK};
use super::{captured, keys, serving, shows_column};

/// The owner picks a non-default merge pair, follows a review and reads
/// Data as of a recorded commit.
fn owner_picks_everything(board: &Board, state: &mut DevToolsState) {
    let owner = board.owner();
    // The tap opens here; it reports the head transitions that follow.
    state.refresh(&board.home, &owner);
    let main = board.main();
    let side = board.cut(main, "side-a");
    board.cut(main, "side-b");
    board.relabel(main, "UX-1", "main-label");
    board.relabel(side, "UX-1", "side-label");
    state.follow_review(board.propose_conflicting_merge(main, side));
    state.select_branches("side-b", "side-a");
    state.select_entity("Task");
    state.refresh(&board.home, &owner);
    assert!(shows_column(state, "Hours"), "the owner reads logged hours");
    let basis = captured(state).data.basis.clone().expect("pinned").expect("read");
    state.time_travel(basis);
    state.refresh(&board.home, &owner);
    let detail = captured(state).branches.shown().expect("the owner reads branches");
    assert_eq!(detail.target.as_deref(), Some("side-b"));
    assert!(detail.review.is_some() && captured(state).data.as_of.is_some());
    assert!(!state.waterfall().is_empty(), "the owner sees the transactions");
}

#[test]
fn switching_to_a_contractor_forgets_branches_transactions_and_confidential_data() {
    let board = Board::open("principal-gate");
    let mut state = DevToolsState::default();
    state.attach(&board.home, || {});
    owner_picks_everything(&board, &mut state);

    let contractor = board.contractor();
    state.refresh(&board.home, &contractor);
    let views = captured(&state);
    assert!(matches!(views.branches, BranchesView::Withheld), "no branch is read");
    assert!(state.waterfall().is_withheld() && state.waterfall().is_empty());
    assert_eq!(views.data.as_of, None, "time travel is forgotten");
    assert!(views.indexes.withheld && views.indexes.signal.is_none());
    assert!(views.storage.journal.is_none(), "the cross-branch journal is withheld");
    assert!(!views.auth.ability_chips().iter().any(|(_, held)| *held));

    state.select_entity("Task");
    state.refresh(&board.home, &contractor);
    let shown = keys(&state);
    assert!(!shown.is_empty(), "the contractor browses its sprint's tasks");
    assert!(!shown.contains(&SECRET_TASK.to_owned()), "a confidential task is not shown");
    assert!(shows_column(&state, "Label"), "disclosed labels are shown");
    assert!(!shows_column(&state, "Hours"), "hours are not disclosed");
    drop(contractor);

    let owner = board.owner();
    state.refresh(&board.home, &owner);
    let detail = captured(&state).branches.shown().expect("the owner reads branches again");
    assert_eq!(detail.target, Some(serving(&state)), "the target pick fell back to the serving branch");
    assert!(detail.review.is_none(), "the followed review is forgotten");
    assert_eq!(captured(&state).data.as_of, None);
}
