//! The branch list: one cheap row per listed branch, colored by its graph
//! lane when shown, saying `target` / `source` when compared, with 1-click
//! `Compare` and `Pin` controls. Listing a branch never walks its history.
use spenstar_ui::egui::{vec2, Align, Layout, RichText, ScrollArea, Sense, Stroke, Ui};
use spenstar_ui::feedback::Tone;

use super::super::chips::chip_button;
use super::super::chrome::{ACCENT, AMBER, BORDER, MUTED, TEXT};
use super::super::intent::Intent;
use super::super::widgets::{notice, section};
use super::graph::lane_color;
use super::text::{tally, Part};
use crate::capture::branches::{BranchRow, BranchesDetail};

const ROW: f32 = 22.;
const MAX_LIST: f32 = 140.;

pub(super) fn draw(ui: &mut Ui, detail: &BranchesDetail, intents: &mut Vec<Intent>) {
    let rows = match &detail.branches {
        Ok(rows) => rows,
        Err(denial) => return notice(ui, "CATALOG REFUSED", Tone::Danger, denial),
    };
    section(ui, &format!("Branches · {}", rows.len()));
    if let Err(denial) = &detail.serving {
        notice(ui, "SERVING REFUSED", Tone::Danger, denial);
    }
    ScrollArea::vertical()
        .id_salt("branches_list")
        .max_height(MAX_LIST)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for row in rows {
                branch_row(ui, detail, row, intents);
            }
        });
}

fn branch_row(ui: &mut Ui, detail: &BranchesDetail, row: &BranchRow, intents: &mut Vec<Intent>) {
    let name = row.info.name.as_str();
    let target = detail.target.as_deref().unwrap_or_default();
    let source = detail.source.as_deref().unwrap_or_default();
    let lane = detail.graph.as_ref().ok().and_then(|graph| graph.lane_of(name));
    ui.allocate_ui_with_layout(vec2(ui.available_width(), ROW), Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 5.;
        lane_dot(ui, lane);
        ui.label(RichText::new(name).monospace().size(11.5).strong().color(TEXT));
        ui.label(RichText::new(format!("r{}", row.info.revision)).monospace().size(10.5).color(MUTED));
        marks(ui, row, name == target, name == source);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            controls(ui, row, (target, source), lane.is_some(), intents);
        });
    });
}

fn lane_dot(ui: &mut Ui, lane: Option<usize>) {
    let (rect, _) = ui.allocate_exact_size(vec2(10., ROW), Sense::hover());
    match lane {
        Some(lane) => ui.painter().circle_filled(rect.center(), 4., lane_color(lane)),
        None => ui.painter().circle_stroke(rect.center(), 3.5, Stroke::new(1., BORDER)),
    };
}

fn marks(ui: &mut Ui, row: &BranchRow, target: bool, source: bool) {
    let says = [
        (target, "target", ACCENT),
        (source, "source", AMBER),
        (row.info.serving, "serving", MUTED),
        (row.protected, "protected", AMBER),
        (row.open_obligations, "obligations", AMBER),
    ];
    let parts: Vec<Part> = says
        .into_iter()
        .filter(|(on, _, _)| *on)
        .map(|(_, text, color)| (text.to_owned(), color))
        .collect();
    tally(ui, &parts);
}

/// `Compare` makes the branch the source (swapping when it is the target);
/// `Pin` adds a branch that is neither serving nor compared to the graph.
fn controls(ui: &mut Ui, row: &BranchRow, pair: (&str, &str), on_graph: bool, intents: &mut Vec<Intent>) {
    let (target, source) = pair;
    let name = row.info.name.as_str();
    let compared = name == target || name == source;
    if !row.info.serving && !compared {
        let pin = if on_graph { "Unpin" } else { "Pin" };
        if chip_button(ui, pin, on_graph) {
            intents.push(Intent::TogglePin(name.to_owned()));
        }
    }
    if name != source && chip_button(ui, "Compare", false) {
        let target = if name == target { source } else { target };
        intents.push(Intent::SelectBranches { target: target.to_owned(), source: name.to_owned() });
    }
}
