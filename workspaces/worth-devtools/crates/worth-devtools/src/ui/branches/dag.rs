//! The commit graph's rows: one per commit across every visible lane, with
//! its `#ordinal · gen N`, colored branch-head pills, fork-base and merge
//! marks, an `As-Of` chip to time-travel to it, and `Load older commits`.
use spenstar_ui::egui::{vec2, Align, Layout, RichText, Sense, Ui};
use spenstar_ui::feedback::Tone;

use super::super::chips::{chip, chip_button};
use super::super::chrome::{ACCENT, AMBER, MUTED, TEXT};
use super::super::intent::Intent;
use super::super::widgets::{muted, notice, section};
use super::graph::{graph_width, lane_color, paint, Placed, ROW_H};
use crate::capture::branches::{BranchGraph, BranchTipBadge, BranchesDetail, GraphCommitRow};

pub(super) fn draw(ui: &mut Ui, detail: &BranchesDetail, intents: &mut Vec<Intent>) {
    section(ui, "Commit Graph");
    let graph = match &detail.graph {
        Ok(graph) => graph,
        Err(denial) => return notice(ui, "HISTORY REFUSED", Tone::Danger, denial),
    };
    if graph.rows.is_empty() {
        return muted(ui, "No commits recorded yet.");
    }
    let width = graph_width(graph.lanes.len());
    let mut placed = Placed { left: ui.cursor().left(), ys: Vec::with_capacity(graph.rows.len()), bottom: 0. };
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.;
        for row in &graph.rows {
            placed.ys.push(commit_row(ui, row, width, intents));
        }
    });
    // Only a mainline parent past the window dangles (see `graph::edge`).
    let truncated = graph.rows.iter().filter_map(|row| row.parents.first()).any(|p| graph.row_of(*p).is_none());
    placed.bottom = placed.ys.last().copied().unwrap_or_default() + ROW_H * 0.9;
    paint(ui.painter(), graph, &placed);
    if truncated || graph.has_older {
        older(ui, graph, width, intents);
    }
}

/// One commit row; returns its center y for the painter.
fn commit_row(ui: &mut Ui, row: &GraphCommitRow, width: f32, intents: &mut Vec<Intent>) -> f32 {
    let size = vec2(ui.available_width(), ROW_H);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 6.;
        let (rail, _) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::hover());
        let head = !row.branch_tips.is_empty();
        let ordinal = RichText::new(format!("#{}", row.ordinal)).monospace().size(11.5).strong();
        ui.label(ordinal.color(if head { TEXT } else { MUTED }));
        if let Some(generation) = row.generation {
            ui.label(RichText::new(format!("gen {generation}")).size(10.5).color(MUTED));
        }
        for tip in &row.branch_tips {
            tip_pills(ui, tip);
        }
        if row.is_fork_base {
            ui.label(RichText::new("fork base").size(10.5).italics().color(lane_color(row.lane)));
        }
        if row.parents.len() > 1 {
            ui.label(RichText::new("merge").size(10.5).italics().color(AMBER));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if chip_button(ui, "As-Of", false) {
                intents.push(Intent::TimeTravel(row.commit));
            }
        });
        rail.center().y
    })
    .inner
}

/// The `primary · r5` tip label in its lane's color, then `serving` and
/// `protected` in plain text.
pub(super) fn tip_pills(ui: &mut Ui, tip: &BranchTipBadge) {
    let color = lane_color(tip.lane);
    let text = format!("{} · r{}", tip.name, tip.revision);
    chip(ui, &text, color.gamma_multiply(0.22), color, TEXT);
    if tip.serving {
        ui.label(RichText::new("serving").size(10.5).color(ACCENT));
    }
    if tip.protected {
        ui.label(RichText::new("protected").size(10.5).color(AMBER));
    }
}

/// The `… earlier` mark under the dashed tails and the button that loads
/// one more page of commits on every visible lane.
fn older(ui: &mut Ui, graph: &BranchGraph, width: f32, intents: &mut Vec<Intent>) {
    ui.add_space(ROW_H * 0.35);
    ui.horizontal(|ui| {
        ui.add_space(4.);
        ui.label(RichText::new("… earlier").size(10.5).italics().color(MUTED));
        ui.add_space((width - 50.).max(4.));
        if graph.has_older && chip_button(ui, "Load older commits", false) {
            intents.push(Intent::LoadOlderCommits);
        }
    });
}
