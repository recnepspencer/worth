//! WORTH DevTools: a docked, Chrome-DevTools-style inspector for any
//! `worth_query_host::Home<P>`, drawn with `spenstar-ui`.
//!
//! One call docks it:
//!
//! ```ignore
//! worth_devtools::dock(ui, &home, &session, &mut devtools_state);
//! ```
//!
//! Everything it shows is read through public `worth-query-host` facades:
//! the installed `SchemaCatalog`, governed `inspect()` pages pinned to one
//! snapshot, Semantic Git through `session.branches()`, the Home transaction
//! tap, Signal and Bridge diagnostics, and storage health. It wakes on
//! `Home::on_commit`, the transaction tap and the branch catalog watch, never
//! by polling.
#![forbid(unsafe_code)]

pub mod capture;
mod state;
mod ui;

use worth_query_host::{Home, InstallableProgram, Session};

pub use state::{DevToolsState, DevToolsTab, DockSide, WATERFALL_NOTICE};
pub use ui::draw_panel;

/// Docks DevTools inside `ui` when it is open. Call before the app's central
/// panel. The first open attaches its subscriptions, waking egui on each
/// commit, transaction or branch-catalog change, and a replaced or reopened
/// Home is re-attached before anything is read from it; a closed dock
/// subscribes nothing and returns at once.
pub fn dock<P: InstallableProgram>(
    ui: &mut spenstar_ui::egui::Ui,
    home: &Home<P>,
    session: &Session<'_, P>,
    state: &mut DevToolsState,
) {
    if !state.open {
        return;
    }
    if !state.is_attached_to(home) {
        let ctx = ui.ctx().clone();
        state.attach(home, move || ctx.request_repaint());
    }
    if state.needs_refresh(session) {
        state.refresh(home, session);
    }
    draw_panel(ui, state);
    if state.needs_refresh(session) {
        state.refresh(home, session);
        ui.ctx().request_repaint();
    }
}
