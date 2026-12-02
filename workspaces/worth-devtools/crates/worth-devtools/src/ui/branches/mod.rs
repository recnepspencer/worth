//! The Branches tab: on the left (~40%) the branch list and the multi-lane
//! commit graph of the serving branch, the compared pair and pinned
//! branches; on the right (~60%) the sticky compare toolbar, the diff filter
//! strip and one GitHub-style hunk card per changed record.
mod compare;
mod dag;
mod diff;
mod filter;
mod graph;
mod hunks;
mod pills;
mod review;
mod rows;
mod text;

use spenstar_ui::egui::{Align, Layout, ScrollArea, Ui, Vec2};
use spenstar_ui::feedback::Tone;

use super::intent::Intent;
use super::widgets::notice;
use crate::capture::branches::{filter_hunks, BranchesDetail, BranchesView, DiffFilter, DiffMode};
use crate::state::Selection;

const WITHHELD: &str = "Whole-product operator authority (ReadBranches) required to read branches";

pub(crate) fn draw(ui: &mut Ui, view: &BranchesView, selection: &Selection, intents: &mut Vec<Intent>) {
    let Some(detail) = view.shown() else {
        return notice(ui, "⊘ WITHHELD", Tone::Warning, WITHHELD);
    };
    let total_w = ui.available_width().max(320.);
    let height = ui.available_height().max(140.);
    let left_w = (total_w * 0.4).clamp(240., (total_w - 260.).max(240.));
    let right_w = (total_w - left_w - 14.).max(220.);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.;
        left_pane(ui, detail, Vec2::new(left_w, height), intents);
        ui.separator();
        right_pane(ui, detail, selection, Vec2::new(right_w, height), intents);
    });
}

fn left_pane(ui: &mut Ui, detail: &BranchesDetail, size: Vec2, intents: &mut Vec<Intent>) {
    ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
        ui.set_min_width(size.x);
        ui.set_max_width(size.x);
        pills::draw(ui, detail, intents);
        let remaining = ui.available_height().max(80.);
        ScrollArea::vertical()
            .id_salt("branches_graph")
            .max_height(remaining)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(size.x - 10.);
                dag::draw(ui, detail, intents);
            });
    });
}

fn right_pane(
    ui: &mut Ui,
    detail: &BranchesDetail,
    selection: &Selection,
    size: Vec2,
    intents: &mut Vec<Intent>,
) {
    // A raw diff has no conflicts: `Conflicts only` never hides its hunks.
    let raw = detail.mode == DiffMode::RawDiff;
    let conflicts_only = selection.diff_filter.conflicts_only && !raw;
    let filter = DiffFilter { conflicts_only, ..selection.diff_filter.clone() };
    let shown = filter_hunks(&detail.hunks, &filter);
    ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
        ui.set_min_width(size.x);
        ui.set_max_width(size.x);
        compare::draw(ui, detail, intents);
        ui.add_space(5.);
        if !detail.hunks.is_empty() {
            filter::draw(ui, detail.mode, &filter, &shown, intents);
            ui.add_space(5.);
        }
        let remaining = ui.available_height().max(80.);
        ScrollArea::vertical()
            .id_salt("branches_diff")
            .max_height(remaining)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(size.x - 12.);
                diff::draw(ui, detail, &shown);
            });
    });
}
