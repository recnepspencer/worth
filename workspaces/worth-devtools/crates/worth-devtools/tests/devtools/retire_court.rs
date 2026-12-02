//! DevTools owns its subscriptions, so it never keeps a Home from retiring.
use worth_devtools::DevToolsState;
use worth_query_host::facade::DEFAULT_HOST_EXECUTION_POLICY;

use super::board::Board;

#[test]
fn the_home_retires_while_the_dock_holds_its_subscriptions() {
    let board = Board::open("retire");
    let mut state = DevToolsState::default();
    state.attach(&board.home, || {});
    let owner = board.owner();
    state.refresh(&board.home, &owner);
    assert!(state.is_attached() && !state.waterfall().is_withheld(), "every watch is open");
    drop(owner);

    let Board { home, .. } = board;
    let retired = home.retire(DEFAULT_HOST_EXECUTION_POLICY);

    assert!(retired.is_ok(), "the Home retires while docked: {retired:?}");
    assert!(state.is_attached(), "the dock still holds its guards");
    drop(state);
}
