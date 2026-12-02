//! The sticky compare toolbar: `Target ▾ ← Source ▾`, `←→ Swap` and the
//! `[Merge Preview | Raw Diff]` toggle, then the comparison and the followed
//! review summarized in plain colored text.
use spenstar_ui::egui::{Align, ComboBox, CornerRadius, Frame, Layout, Margin, RichText, Stroke, Ui};

use super::super::chips::chip_button;
use super::super::chrome::{ACCENT, BORDER, GREEN, MUTED, RED, SURFACE};
use super::text::{plural, tally, Part};
use super::super::intent::Intent;
use super::review;
use crate::capture::branches::{BranchRow, BranchesDetail, DiffMode};

pub(super) fn draw(ui: &mut Ui, detail: &BranchesDetail, intents: &mut Vec<Intent>) {
    let rows = detail.branches.as_deref().unwrap_or(&[]);
    let target = detail.target.as_deref().unwrap_or("?");
    let source = detail.source.as_deref().unwrap_or("?");
    Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1., BORDER))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                selectors(ui, rows, (target, source), intents);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    mode_toggle(ui, detail.mode, intents);
                });
            });
            ui.add_space(4.);
            summary(ui, detail);
        });
}

fn selectors(ui: &mut Ui, rows: &[BranchRow], pair: (&str, &str), intents: &mut Vec<Intent>) {
    let (target, source) = pair;
    ui.spacing_mut().item_spacing.x = 6.;
    ui.label(RichText::new("Target").size(11.).color(MUTED));
    if let Some(next) = branch_combo(ui, "cmp_target", target, rows) {
        intents.push(Intent::SelectBranches { target: next, source: source.to_owned() });
    }
    ui.label(RichText::new("←").size(12.).strong().color(ACCENT));
    ui.label(RichText::new("Source").size(11.).color(MUTED));
    if let Some(next) = branch_combo(ui, "cmp_source", source, rows) {
        intents.push(Intent::SelectBranches { target: target.to_owned(), source: next });
    }
    if rows.len() > 1 && chip_button(ui, "←→ Swap", false) {
        intents.push(Intent::SelectBranches { target: source.to_owned(), source: target.to_owned() });
    }
}

fn branch_combo(ui: &mut Ui, id: &str, selected: &str, rows: &[BranchRow]) -> Option<String> {
    let mut picked = None;
    ComboBox::from_id_salt(id)
        .selected_text(RichText::new(selected).monospace().size(11.5))
        .width(132.)
        .show_ui(ui, |ui| {
            for row in rows {
                let name = &row.info.name;
                if ui.selectable_label(name == selected, name).clicked() && name != selected {
                    picked = Some(name.clone());
                }
            }
        });
    picked
}

/// The segmented toggle, drawn right to left: `Raw Diff` then `Merge Preview`.
fn mode_toggle(ui: &mut Ui, mode: DiffMode, intents: &mut Vec<Intent>) {
    ui.spacing_mut().item_spacing.x = 0.;
    for option in [DiffMode::RawDiff, DiffMode::MergePreview] {
        if chip_button(ui, option.label(), mode == option) && mode != option {
            intents.push(Intent::DiffMode(option));
        }
    }
}

/// `primary r5 ← side r7 · 2 records · 2 auto-merged · 1 conflict · Review #3 · Open`
/// in plain colored text.
fn summary(ui: &mut Ui, detail: &BranchesDetail) {
    let revs = match (&detail.preview, &detail.raw) {
        (Some(Ok(p)), _) => Some(format!("{} r{} ← {} r{}", p.target, p.target_rev, p.source, p.source_rev)),
        (_, Some(Ok(r))) => Some(format!("{} r{} → {} r{}", r.from, r.from_rev, r.to, r.to_rev)),
        _ => None,
    };
    let records = detail.hunks.len();
    let mut parts: Vec<Part> = revs.into_iter().map(|revs| (revs, MUTED)).collect();
    if records > 0 {
        parts.push((plural(records, "record"), MUTED));
    }
    parts.extend(match detail.mode {
        DiffMode::MergePreview => preview_parts(detail),
        DiffMode::RawDiff => raw_parts(detail),
    });
    ui.horizontal(|ui| {
        tally(ui, &parts);
        if let Some(review) = &detail.review {
            ui.label(RichText::new("·").size(11.).color(MUTED));
            review::status(ui, review);
        }
    });
}

fn preview_parts(detail: &BranchesDetail) -> Vec<Part> {
    let auto: usize = detail.hunks.iter().map(|h| h.auto_merged()).sum();
    let conflicts: usize = detail.hunks.iter().map(|h| h.conflicts()).sum();
    let auto = (auto > 0).then(|| (format!("{auto} auto-merged"), GREEN));
    let conflicts = (conflicts > 0).then(|| (plural(conflicts, "conflict"), RED));
    auto.into_iter().chain(conflicts).collect()
}

fn raw_parts(detail: &BranchesDetail) -> Vec<Part> {
    let (added, removed) = detail.hunks.iter().map(|h| h.signs()).fold((0, 0), |a, s| (a.0 + s.0, a.1 + s.1));
    vec![(format!("+{added}"), GREEN), (format!("-{removed}"), RED)]
}
