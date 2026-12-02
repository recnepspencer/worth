//! The diff filter strip: `[All | Conflicts only]` in Merge Preview, an
//! inline `Filter records...` search, and `1–25 of N · ◀ Prev / Next ▶`.
use spenstar_ui::egui::{Align, Layout, RichText, TextEdit, Ui};

use super::super::chips::chip_button;
use super::super::chrome::MUTED;
use super::super::intent::Intent;
use crate::capture::branches::{DiffFilter, DiffMode, FilteredHunks};

pub(super) fn draw(
    ui: &mut Ui,
    mode: DiffMode,
    filter: &DiffFilter,
    shown: &FilteredHunks<'_>,
    intents: &mut Vec<Intent>,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.;
        if mode == DiffMode::MergePreview {
            scope_toggle(ui, filter, intents);
        }
        let mut text = filter.text.clone();
        let edit = TextEdit::singleline(&mut text).hint_text("Filter records...").desired_width(170.);
        if ui.add(edit).changed() {
            intents.push(Intent::DiffFilter(DiffFilter { text, page: 0, ..filter.clone() }));
        }
        if !filter.text.is_empty() && chip_button(ui, "×", false) {
            intents.push(Intent::DiffFilter(DiffFilter { text: String::new(), page: 0, ..filter.clone() }));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| pager(ui, filter, shown, intents));
    });
}

fn scope_toggle(ui: &mut Ui, filter: &DiffFilter, intents: &mut Vec<Intent>) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 0.;
        for (label, conflicts_only) in [("All", false), ("Conflicts only", true)] {
            let active = filter.conflicts_only == conflicts_only;
            if chip_button(ui, label, active) && !active {
                intents.push(Intent::DiffFilter(DiffFilter { conflicts_only, page: 0, ..filter.clone() }));
            }
        }
    });
}

/// Drawn right to left: `Next ▶`, `◀ Prev`, then the range.
fn pager(ui: &mut Ui, filter: &DiffFilter, shown: &FilteredHunks<'_>, intents: &mut Vec<Intent>) {
    let page = shown.page_index;
    if shown.pages > 1 {
        if page + 1 < shown.pages && chip_button(ui, "Next ▶", false) {
            intents.push(Intent::DiffFilter(DiffFilter { page: page + 1, ..filter.clone() }));
        }
        if page > 0 && chip_button(ui, "◀ Prev", false) {
            intents.push(Intent::DiffFilter(DiffFilter { page: page - 1, ..filter.clone() }));
        }
    }
    ui.label(RichText::new(shown.range_label()).monospace().size(10.5).color(MUTED));
}
