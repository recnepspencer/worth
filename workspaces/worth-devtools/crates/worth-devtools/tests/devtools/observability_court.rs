//! What a write cost: each waterfall row's time from call to commit or
//! refusal, authorization counters in the drawer's ledger and summed by
//! owner on the Auth tab, and each reachability closure's size, ceiling and
//! readers on the Indexes tab. All of it is withheld from a principal
//! without whole-product read authority.
use std::collections::BTreeMap;
use std::time::Duration;

use spenstar_ui::egui::Context;
use worth_devtools::capture::indexes::closure_rows;
use worth_devtools::capture::ledger::{authorization_work, ledger_rows};
use worth_devtools::capture::transactions::duration_text;
use worth_devtools::capture::{AuthorizationWork, ClosureRow, TransactionFilter};
use worth_devtools::{DevToolsState, DevToolsTab};
use worth_query_host::facade::diagnostics::{
    ReachabilityOverBudget, WorkLedgerSummary, WorthQueryReachabilityClosureState,
};

use super::board::{Board, BLOCKS_CLOSURE, BLOCKS_DEPTH};
use super::captured;
use super::ui_smoke_court::frame;

fn counts(entries: &[(&str, u64)]) -> BTreeMap<String, u64> {
    entries.iter().map(|(owner, count)| ((*owner).to_owned(), *count)).collect()
}

/// The `Blocks` closure's row from the board's own catalog.
fn blocks_row(state: &DevToolsState) -> ClosureRow {
    let closures = captured(state).indexes.closures.clone().expect("the owner reads closures");
    let closures = closures.expect("closures are observed");
    closures.into_iter().find(|row| row.index == BLOCKS_CLOSURE).expect("Blocks keeps a closure")
}

#[test]
fn each_write_row_is_timed_from_its_call_and_a_branch_cut_is_not() {
    let board = Board::open("timed-rows");
    let mut state = DevToolsState::default();
    state.attach(&board.home, || {});
    let owner = board.owner();
    state.refresh(&board.home, &owner);
    let main = board.main();
    board.relabel(main, "UX-1", "timed");
    board.log_no_hours(main, "OPS-1");
    board.cut(main, "timed-side");
    state.refresh(&board.home, &owner);

    let rows = state.waterfall().filtered(TransactionFilter::All);
    let [cut, refused, relabel] = rows[..] else { panic!("three rows, newest first: {rows:#?}") };
    assert!(relabel.duration().is_some() && refused.duration().is_some(), "{rows:#?}");
    assert_eq!(cut.duration(), None, "a branch operation is not timed: {cut:#?}");
    assert_eq!(duration_text(None), "—");
    assert_eq!(duration_text(Some(Duration::from_micros(250))), "250 µs");
    assert_eq!(duration_text(Some(Duration::from_micros(2_500))), "2.5 ms");
}

#[test]
fn the_drawer_lists_only_counted_authorization_work_and_the_auth_tab_sums_it_by_owner() {
    let probe = WorkLedgerSummary {
        authorization_paths_evaluated: counts(&[("AwaitTask", 2)]),
        authorization_edges_inspected: counts(&[("AwaitTask", 5)]),
        authorization_index_entries_read: counts(&[("AwaitTask", 1)]),
        authorization_index_fallbacks: counts(&[("AwaitTask", 0)]),
        ..WorkLedgerSummary::default()
    };
    let rows: Vec<_> = ledger_rows(&probe).into_iter().map(|row| (row.work, row.count)).collect();
    let expected = [("auth path eval", 2), ("auth edge inspected", 5), ("auth closure entry read", 1)];
    assert_eq!(rows, expected, "a zero counter is not listed");

    let fallback = WorkLedgerSummary {
        authorization_paths_evaluated: counts(&[("AwaitTask", 1), ("WorkOnTask", 3)]),
        authorization_index_fallbacks: counts(&[("AwaitTask", 1)]),
        authorization_verdicts_reused: counts(&[("WorkOnTask", 4)]),
        ..WorkLedgerSummary::default()
    };
    let summed = authorization_work([&probe, &fallback]);
    let await_task = AuthorizationWork {
        owner: "AwaitTask".into(),
        paths_evaluated: 3,
        edges_inspected: 5,
        index_entries_read: 1,
        index_fallbacks: 1,
        verdicts_reused: 0,
    };
    assert_eq!(summed[0], await_task);
    assert_eq!((summed[1].paths_evaluated, summed[1].verdicts_reused), (3, 4));

    let board = Board::open("auth-work");
    let mut state = DevToolsState::default();
    state.attach(&board.home, || {});
    let owner = board.owner();
    state.refresh(&board.home, &owner);
    board.relabel(board.main(), "UX-1", "observed");
    state.refresh(&board.home, &owner);
    let observed = captured(&state).auth.observed.clone().expect("the owner sees auth work");
    assert_eq!(observed, state.waterfall().authorization_work());
    state.open = true;
    state.tab = DevToolsTab::Auth;
    frame(&Context::default(), |ui| worth_devtools::dock(ui, &board.home, &owner, &mut state));
    drop(owner);
    let contractor = board.contractor();
    state.refresh(&board.home, &contractor);
    assert_eq!(captured(&state).auth.observed, None, "auth work is withheld");
}

#[test]
fn the_indexes_tab_shows_the_blocks_closure_its_ceiling_and_the_ability_that_reads_it() {
    let board = Board::open("closures");
    let mut state = DevToolsState::default();
    state.attach(&board.home, || {});
    let owner = board.owner();
    state.refresh(&board.home, &owner);

    let blocks = blocks_row(&state);
    assert_eq!((blocks.relation.as_str(), blocks.materialized), ("Blocks", false), "{blocks:#?}");
    assert_eq!(blocks.pairs, 1, "UX-1 waits on OPS-1");
    assert_eq!((blocks.max_depth, blocks.max_pairs), (Some(BLOCKS_DEPTH), Some(4_096)));
    assert_eq!(blocks.over_budget, None);
    assert_eq!(blocks.budget_text(), "within");
    assert_eq!(blocks.abilities, vec!["AwaitTask".to_owned()], "{blocks:#?}");

    // The same closure past its declared depth: readers walk the relation live.
    let over = WorthQueryReachabilityClosureState {
        relation: blocks.relation.clone(),
        materialized: false,
        index: BLOCKS_CLOSURE.to_owned(),
        pairs: 0,
        over_budget: Some(ReachabilityOverBudget::Depth { maximum_depth: BLOCKS_DEPTH }),
    };
    let [over] = &closure_rows(&[over], &captured(&state).schema)[..] else { panic!("one row") };
    assert_eq!(over.budget_text(), format!("over depth {BLOCKS_DEPTH} → live walk"));
    assert_eq!((over.max_depth, &over.abilities), (blocks.max_depth, &blocks.abilities));

    state.open = true;
    state.tab = DevToolsTab::Indexes;
    frame(&Context::default(), |ui| worth_devtools::dock(ui, &board.home, &owner, &mut state));
    drop(owner);
    let contractor = board.contractor();
    state.refresh(&board.home, &contractor);
    assert!(captured(&state).indexes.closures.is_none(), "closures are withheld");
}
