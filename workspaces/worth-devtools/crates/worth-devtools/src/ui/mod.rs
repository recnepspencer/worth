//! The dock: a resizable bottom or right panel in Chrome DevTools dark, a
//! toolbar of seven tabs and the selected tab's view of the last capture.
mod auth;
mod branches;
mod chips;
mod chrome;
mod data;
mod format;
mod indexes;
mod intent;
mod layout;
mod paint;
mod schema;
mod storage;
mod toolbar;
mod transactions;
mod widgets;

use spenstar_ui::egui::{Frame, Margin, Panel, Stroke, Ui};
use spenstar_ui::feedback::Tone;

use crate::capture::Captured;
use crate::state::{DevToolsState, DevToolsTab, DockSide};

use self::chrome::{BACKGROUND, BORDER};
use self::intent::Intent;
use self::widgets::{muted, notice};

/// Draws the open dock inside `ui` from the last capture and applies what
/// the reader asked for. [`crate::dock`] refreshes and calls this; an app
/// that refreshes on its own schedule may call it directly.
pub fn draw_panel(ui: &mut Ui, state: &mut DevToolsState) {
    if !state.open {
        return;
    }
    let ctx = ui.ctx().clone();
    let mut intents = Vec::new();
    chrome::scoped(&ctx, || panel(ui, state, &mut intents));
    for intent in intents {
        state.apply(intent);
    }
}

fn panel(ui: &mut Ui, state: &DevToolsState, intents: &mut Vec<Intent>) {
    let frame = Frame::new()
        .fill(BACKGROUND)
        .stroke(Stroke::new(1., BORDER))
        .inner_margin(Margin::symmetric(10, 6));
    // A new opening share re-opens the dock at that size.
    let id = match state.dock_share {
        Some(share) => format!("worth_devtools@{}", share.to_bits()),
        None => "worth_devtools".to_owned(),
    };
    let id = id.as_str();
    let panel = match state.dock {
        DockSide::Right => {
            let width = (ui.available_width() * state.dock_share.unwrap_or(0.45)).max(320.);
            Panel::right(id).default_size(width).min_size(320.)
        }
        DockSide::Bottom => {
            let height = (ui.available_height() * state.dock_share.unwrap_or(0.55)).max(180.);
            Panel::bottom(id).default_size(height).min_size(180.)
        }
    };
    panel.resizable(true).frame(frame).show(ui, |ui| {
        ui.set_style(ui.ctx().global_style());
        toolbar::draw(ui, state, intents);
        ui.separator();
        let Some(captured) = state.captured() else {
            muted(ui, "Capturing…");
            return;
        };
        for error in &captured.errors {
            notice(ui, "CAPTURE REFUSED", Tone::Danger, error);
        }
        body(ui, state, captured, intents);
    });
}

fn body(ui: &mut Ui, state: &DevToolsState, captured: &Captured, intents: &mut Vec<Intent>) {
    let selection = state.selection();
    match state.tab {
        DevToolsTab::Schema => schema::draw(ui, &captured.schema, selection, intents),
        DevToolsTab::Data => data::draw(ui, &captured.data, selection, intents),
        DevToolsTab::Branches => branches::draw(ui, &captured.branches, selection, intents),
        DevToolsTab::Transactions => {
            transactions::draw(ui, state.waterfall(), &captured.schema, selection, intents);
        }
        DevToolsTab::Indexes => indexes::draw(ui, &captured.indexes),
        DevToolsTab::Auth => auth::draw(ui, &captured.auth, &captured.data.probes),
        DevToolsTab::Storage => storage::draw(ui, &captured.storage, intents),
    }
}
