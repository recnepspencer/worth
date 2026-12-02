//! One refresh after real work fills every tab from public facades.
use worth_devtools::capture::branches::ReviewStatus;
use worth_devtools::DevToolsState;

use super::board::{Board, SECRET_TASK};
use super::{captured, keys, serving};

/// Two branches relabel one task apart and log hours on another, one opens
/// a task, and a review of merging them stays open.
fn diverged(board: &Board, state: &mut DevToolsState) {
    let main = board.main();
    let side = board.cut(main, "side");
    board.relabel(main, "UX-1", "main-label");
    board.relabel(side, "UX-1", "side-label");
    board.log_hours(main, "OPS-1", 2);
    board.log_hours(side, "OPS-1", 5);
    board.open_task(side, "UX-2");
    state.follow_review(board.propose_conflicting_merge(main, side));
}

#[test]
fn refreshing_an_attached_dock_fills_all_seven_tabs() {
    let board = Board::open("seven-tabs");
    let mut state = DevToolsState::default();
    state.attach(&board.home, || {});
    let owner = board.owner();
    state.refresh(&board.home, &owner);
    diverged(&board, &mut state);
    state.select_entity("Task");
    let target = serving(&state);
    state.select_branches(&target, "side");
    state.refresh(&board.home, &owner);
    let errors = &captured(&state).errors;
    assert!(errors.is_empty(), "no capture was refused: {errors:?}");
    schema_and_data_are_shown(&state);
    branches_are_shown(&state);
    operator_tabs_are_shown(&state);
}

fn schema_and_data_are_shown(state: &DevToolsState) {
    let views = captured(state);
    let schema = &views.schema;
    assert!(schema.entities.iter().any(|entity| entity.name == "Task"));
    let blocks = schema.relations.iter().find(|relation| relation.name == "Blocks");
    assert!(!blocks.expect("Blocks is declared").graph_laws.is_empty(), "Blocks carries its laws");
    assert_eq!(schema.managed_indexes.len(), 1, "the title index is declared");
    assert!(keys(state).contains(&SECRET_TASK.to_owned()), "the owner reads every task");
    let neighborhood = views.data.neighborhood.as_ref().expect("a record is focused");
    assert!(neighborhood.is_ok(), "the focused record's neighbors are shown");
}

fn branches_are_shown(state: &DevToolsState) {
    let branches = captured(state).branches.shown().expect("the owner reads branches");
    let names: Vec<_> = branches.branches.iter().flatten().map(|row| row.info.name.as_str()).collect();
    assert!(names.contains(&"side"), "the catalog lists the cut branch: {names:?}");
    assert!(!branches.graph.as_ref().expect("the graph is read").rows.is_empty());
    let preview = branches.preview.as_ref().expect("a merge is previewed");
    let preview = preview.as_ref().expect("the preview is read");
    assert!(!preview.conflicts.is_empty(), "the apart labels conflict");
    assert!(preview.entities.iter().any(|card| card.key == "UX-2"), "the opened task is a change");
    let hours = preview.entities.iter().flat_map(|card| &card.fields).find_map(|row| row.counter_sum.as_ref());
    let hours = hours.expect("logged hours add up as a MonotonicCounter");
    assert_eq!((hours.base, hours.ours, hours.theirs, hours.merged), (3, 2, 5, 10));
    let review = branches.review.as_ref().expect("the review is followed");
    let review = review.as_ref().expect("the review is read");
    assert!(matches!(review.status, ReviewStatus::Open { .. }), "{:?}", review.status);
}

fn operator_tabs_are_shown(state: &DevToolsState) {
    let views = captured(state);
    let waterfall = state.waterfall();
    assert!(!waterfall.is_withheld() && waterfall.len() >= 4, "the tap reported every action");
    assert!(!views.indexes.withheld && views.indexes.rows.len() == 1);
    assert!(views.indexes.signal.is_some(), "Signal diagnostics are read");
    assert_eq!(views.auth.subject, "owner");
    assert!(views.auth.ability_chips().iter().all(|(_, held)| *held), "the owner holds all six");
    assert!(views.storage.location.is_some(), "a Directory Home names its directory");
    assert!(views.storage.health.is_ok(), "storage health is read");
    let journal = views.storage.journal.as_ref().expect("the journal is paged");
    assert!(!journal.as_ref().expect("the journal is read").rows.is_empty());
}
