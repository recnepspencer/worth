//! Refused writes in the Transaction Waterfall: each sits after the commit it
//! followed, shows its codes and the head it left unchanged, answers the
//! Refused filter, and is withheld from a principal without whole-product
//! read authority.
use spenstar_ui::egui::Context;
use worth_devtools::capture::{TransactionFilter, TransactionRow, WaterfallEntry};
use worth_devtools::{DevToolsState, DevToolsTab};
use worth_query_host::facade::WorthQueryRefusalCategory as Category;

use super::board::{Board, HOURS_NOT_POSITIVE};
use super::ui_smoke_court::frame;

/// The owner logs no hours, a revoked member tries to relabel, then the owner
/// relabels: two refusals and one commit, in that order.
fn refuse_twice_then_commit(board: &Board) {
    let main = board.main();
    board.log_no_hours(main, "OPS-1");
    board.revoked_relabels("UX-1");
    board.relabel(main, "UX-1", "after-refusals");
}

#[test]
fn refused_writes_show_their_codes_unchanged_head_and_answer_the_refused_filter() {
    let board = Board::open("refused-rows");
    let mut state = DevToolsState::default();
    state.attach(&board.home, || {});
    let owner = board.owner();
    state.refresh(&board.home, &owner);
    refuse_twice_then_commit(&board);
    state.refresh(&board.home, &owner);

    let waterfall = state.waterfall();
    let refused = waterfall.filtered(TransactionFilter::Refused);
    let [WaterfallEntry::Refused(denied), WaterfallEntry::Refused(domain)] = refused[..] else {
        panic!("two refused rows, newest first: {refused:#?}");
    };
    assert_eq!(domain.operation_id, "LogHoursOp", "{domain:#?}");
    assert_eq!(domain.domain_refusal_code.as_deref(), Some(HOURS_NOT_POSITIVE));
    assert_eq!(domain.category, Some(Category::Validation));
    assert_eq!(denied.category, Some(Category::PermissionDenied));
    assert!(denied.domain_refusal_code.is_none(), "authority refuses before any rule");
    for row in [domain, denied] {
        assert!(row.head_unchanged(), "nothing committed: {row:#?}");
        assert!(!row.branch_name.is_empty());
    }
    assert!(refused[1].status_text().contains(HOURS_NOT_POSITIVE));

    let committed = waterfall.filtered(TransactionFilter::Committed);
    assert!(committed.iter().all(|row| !row.is_refused()) && !committed.is_empty());
    let all = waterfall.filtered(TransactionFilter::All);
    assert!(!all[0].is_refused(), "the relabel settled last: {all:#?}");
    assert_eq!(all[1].row(), TransactionRow::Refused(denied.seq));
    assert_eq!(waterfall.filtered(TransactionFilter::Actions).len(), all.len());

    // The drawer paints a refused row headless.
    let row = TransactionRow::Refused(domain.seq);
    assert!(waterfall.entry(row).is_some());
    state.inspect_transaction(Some(row));
    state.open = true;
    state.tab = DevToolsTab::Transactions;
    frame(&Context::default(), |ui| worth_devtools::dock(ui, &board.home, &owner, &mut state));
}

#[test]
fn a_contractor_is_shown_no_refusal_and_one_made_while_withheld_is_never_tapped() {
    let board = Board::open("refused-disclosure");
    let mut state = DevToolsState::default();
    state.attach(&board.home, || {});
    let owner = board.owner();
    state.refresh(&board.home, &owner);
    board.revoked_relabels("UX-1");
    state.refresh(&board.home, &owner);
    let seen: Vec<_> = state.waterfall().refusals().map(|r| r.category).collect();
    assert_eq!(seen, vec![Some(Category::PermissionDenied)], "the operator sees the refusal");

    let contractor = board.contractor();
    state.refresh(&board.home, &contractor);
    assert!(state.waterfall().is_withheld(), "the waterfall is withheld");
    assert_eq!(state.waterfall().refusals().count(), 0, "no refusal is shown to the contractor");
    board.revoked_relabels("UX-2");
    state.refresh(&board.home, &contractor);
    assert_eq!(state.waterfall().len(), 0, "its own refusal is withheld too");
    drop(contractor);

    state.refresh(&board.home, &owner);
    assert_eq!(state.waterfall().refusals().count(), 0, "the tap was closed while withheld");
    board.log_no_hours(board.main(), "OPS-1");
    state.refresh(&board.home, &owner);
    let codes: Vec<_> = state.waterfall().refusals().map(|r| r.domain_refusal_code.clone()).collect();
    assert_eq!(codes, vec![Some(HOURS_NOT_POSITIVE.to_owned())]);
}
