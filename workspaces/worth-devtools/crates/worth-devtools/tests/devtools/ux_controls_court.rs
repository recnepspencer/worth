//! Tests for waterfall `⊘ Clear` monotonic `latest_seq`, client-side Data row
//! filtering, and S8 reset of filter state across entity/principal switches.
use worth_devtools::capture::{row_matches_filter, TransactionRow};
use worth_devtools::DevToolsState;

use super::board::Board;
use super::page;

#[test]
fn clearing_waterfall_keeps_latest_seq_monotonic_and_never_replays_old_events() {
    let board = Board::open("waterfall-clear");
    let mut state = DevToolsState::default();
    state.attach(&board.home, || {});
    let owner = board.owner();
    state.refresh(&board.home, &owner);

    let main = board.main();
    board.relabel(main, "UX-1", "first-edit");
    board.log_hours(main, "OPS-1", 3);
    state.refresh(&board.home, &owner);
    let before_count = state.waterfall().len();
    let seq_before = state.waterfall().latest_seq();
    assert!(before_count >= 2 && seq_before >= 2, "initial edits captured");

    state.inspect_transaction(Some(TransactionRow::Committed(seq_before)));
    state.clear_waterfall();
    assert!(state.waterfall().is_empty(), "displayed waterfall cleared");
    assert_eq!(state.waterfall().latest_seq(), seq_before, "latest_seq stayed monotonic");

    state.refresh(&board.home, &owner);
    assert!(state.waterfall().is_empty(), "old tap events did not replay after clear");

    board.relabel(main, "UX-1", "second-edit");
    state.refresh(&board.home, &owner);
    assert_eq!(state.waterfall().len(), 1, "only the post-clear transaction appeared");
    let only = state.waterfall().events().next().expect("new event");
    assert!(only.seq > seq_before, "new event has strictly higher seq");
}

#[test]
fn data_row_filter_matches_key_and_fields_and_resets_on_entity_or_principal_switch() {
    let board = Board::open("data-filter");
    let mut state = DevToolsState::default();
    state.attach(&board.home, || {});
    let owner = board.owner();
    state.select_entity("Task");
    state.refresh(&board.home, &owner);

    let rows = &page(&state).rows;
    assert!(rows.len() >= 2);
    let by_key: Vec<_> = rows.iter().filter(|r| row_matches_filter(r, "ux-1")).collect();
    assert_eq!(by_key.len(), 1);
    assert_eq!(by_key[0].key, "UX-1");

    state.set_data_filter("UX-1");
    assert_eq!(state.data_filter(), "UX-1");
    state.select_entity("Sprint");
    assert!(state.data_filter().is_empty(), "switching entity resets row filter");

    state.set_data_filter("keep-out");
    drop(owner);
    let contractor = board.contractor();
    state.refresh(&board.home, &contractor);
    assert!(state.data_filter().is_empty(), "switching principal clears prior row filter");
}
