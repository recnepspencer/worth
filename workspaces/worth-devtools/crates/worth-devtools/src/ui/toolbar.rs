//! The toolbar: compact Chrome-DevTools underlined tabs with count badges,
//! followed by non-truncating live/as-of mode, branch pill, dock side, Refresh and close.
use spenstar_ui::egui::{Align, Label, Layout, RichText, TextWrapMode, Ui};

use super::chips::{as_of_chip, branch_chip, chip_button, live_chip, underline_tabs};
use super::chrome::ACCENT;
use super::intent::Intent;
use crate::capture::Captured;
use crate::state::{DevToolsState, DevToolsTab, DockSide};

pub(crate) fn draw(ui: &mut Ui, state: &DevToolsState, intents: &mut Vec<Intent>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.;
        ui.add(
            Label::new(RichText::new("WORTH DevTools").size(12.5).strong().color(ACCENT))
                .wrap_mode(TextWrapMode::Extend)
                .selectable(false),
        );
        let counts = tab_counts(state);
        let items: Vec<(&str, Option<usize>)> =
            DevToolsTab::ALL.iter().zip(counts).map(|(tab, c)| (tab.label(), c)).collect();
        let active = DevToolsTab::ALL.iter().position(|t| *t == state.tab).unwrap_or(0);
        if let Some(next) = underline_tabs(ui, &items, active) {
            intents.push(Intent::Tab(DevToolsTab::ALL[next]));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            controls(ui, state, intents);
        });
    });
}

fn controls(ui: &mut Ui, state: &DevToolsState, intents: &mut Vec<Intent>) {
    if chip_button(ui, "×", false) {
        intents.push(Intent::Close);
    }
    if chip_button(ui, "↻ Refresh", false) {
        intents.push(Intent::Refresh);
    }
    for side in [DockSide::Right, DockSide::Bottom] {
        let label = if side == DockSide::Right { "Right" } else { "Bottom" };
        if chip_button(ui, label, state.dock == side) && state.dock != side {
            intents.push(Intent::Dock(side));
        }
    }
    if let Some(branch) = state.captured().and_then(serving_branch) {
        branch_chip(ui, &branch);
    }
    match state.selection().time_travel {
        Some(commit) => as_of_chip(ui, commit.ordinal()),
        None => live_chip(ui),
    }
}

/// The branch the session serves, as the last capture named it.
fn serving_branch(captured: &Captured) -> Option<String> {
    if let Some(Ok(name)) = captured.branches.shown().map(|b| &b.serving) {
        return Some(name.clone());
    }
    match &captured.data.page {
        Some(Ok(page)) => Some(page.branch_name.clone()),
        _ => None,
    }
}

/// Count pills: entities, shown rows, branches, kept transactions, indexes, abilities, journal.
fn tab_counts(state: &DevToolsState) -> [Option<usize>; 7] {
    let waterfall = state.waterfall();
    let transactions = (!waterfall.is_withheld()).then_some(waterfall.len());
    let Some(c) = state.captured() else {
        return [None, None, None, transactions, None, None, None];
    };
    let rows = match &c.data.page {
        Some(Ok(page)) => Some(page.rows.len()),
        _ => None,
    };
    let branches = c.branches.shown().and_then(|b| b.branches.as_ref().ok()).map(Vec::len);
    let journal = match &c.storage.journal {
        Some(Ok(journal)) => Some(journal.rows.len()),
        _ => None,
    };
    [
        Some(c.schema.entities.len()),
        rows,
        branches,
        transactions,
        Some(c.schema.managed_indexes.len()),
        Some(c.schema.authorization.abilities.len()),
        journal,
    ]
}
