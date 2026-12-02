//! The dock draws every tab, docked either side, live and time-travelling,
//! for a whole-product owner and a withheld contractor, with no display.
use spenstar_ui::egui::{Context, RawInput};
use worth_devtools::{DevToolsState, DevToolsTab, DockSide};
use worth_query_host::{Home, Session};

use super::board::{Board, BoardProgram};
use super::captured;

/// Runs one headless frame, discarding the textures no painter uploads.
pub(super) fn frame(ctx: &Context, draw: impl FnMut(&mut spenstar_ui::egui::Ui)) {
    ctx.run_ui(RawInput::default(), draw).textures_delta.clear();
}

/// Draws one frame of every tab on each dock side.
fn draw_every_tab(ctx: &Context, home: &Home<BoardProgram>, session: &Session<'_, BoardProgram>, state: &mut DevToolsState) {
    for dock in [DockSide::Bottom, DockSide::Right] {
        for tab in DevToolsTab::ALL {
            state.dock = dock;
            state.tab = tab;
            frame(ctx, |ui| worth_devtools::dock(ui, home, session, state));
            assert_eq!(state.tab, tab, "drawing {tab:?} changed no selection");
        }
    }
}

#[test]
fn every_tab_draws_headless_for_an_owner_and_a_contractor() {
    let board = Board::open("ui-smoke");
    let main = board.main();
    let side = board.cut(main, "side");
    board.relabel(main, "UX-1", "main-label");
    board.relabel(side, "UX-1", "side-label");
    board.log_hours(side, "OPS-1", 4);
    let ctx = Context::default();
    let mut state = DevToolsState::default();
    state.open = true;

    let owner = board.owner();
    draw_every_tab(&ctx, &board.home, &owner, &mut state);
    assert!(state.is_attached(), "the first open frame attaches");
    assert!(captured(&state).whole_product());
    state.follow_review(board.propose_conflicting_merge(main, side));
    state.select_entity("Task");
    let basis = {
        draw_every_tab(&ctx, &board.home, &owner, &mut state);
        captured(&state).data.basis.clone().expect("pinned").expect("read")
    };
    state.time_travel(basis);
    draw_every_tab(&ctx, &board.home, &owner, &mut state);
    assert_eq!(captured(&state).data.as_of, Some(basis), "the banner frame read as of");
    drop(owner);

    let contractor = board.contractor();
    assert!(state.needs_refresh(&contractor), "another principal's views are stale");
    draw_every_tab(&ctx, &board.home, &contractor, &mut state);
    assert!(!captured(&state).whole_product(), "the contractor's frames withhold");
}

#[test]
fn a_closed_dock_neither_attaches_nor_captures() {
    let board = Board::open("ui-closed");
    let owner = board.owner();
    let mut state = DevToolsState::default();
    frame(&Context::default(), |ui| worth_devtools::dock(ui, &board.home, &owner, &mut state));
    assert!(!state.is_attached() && state.captured().is_none());
}
