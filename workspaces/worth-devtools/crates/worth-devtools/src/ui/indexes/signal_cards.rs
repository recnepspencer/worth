//! Structured dark metric cards for Signal Graph, Reactivity Metrics, and
//! Bridge Last Explanations (replacing the raw Debug pretty-print dump).
use spenstar_ui::egui::{Align, CornerRadius, Frame, Layout, Margin, RichText, Stroke, Ui, Vec2};
use spenstar_ui::feedback::Tone;

use super::super::chips::chip;
use super::super::chrome::{ACCENT, BACKGROUND, BORDER, GREEN, MUTED, SURFACE, TEXT};
use super::super::widgets::{kv, muted, notice};
use crate::capture::{IndexesView, SignalDiagnosticsView};

pub(super) fn draw(ui: &mut Ui, view: &IndexesView) {
    let total_w = ui.available_width().max(320.);
    let col_w = ((total_w - 16.) / 3.).max(180.);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.;
        match &view.signal {
            Some(Ok(sig)) => {
                metric_column(ui, col_w, |ui| graph_card(ui, sig));
                metric_column(ui, col_w, |ui| reactivity_card(ui, sig));
            }
            Some(Err(denial)) => {
                metric_column(ui, col_w * 2. + 8., |ui| {
                    notice(ui, "SIGNAL REFUSED", Tone::Danger, denial);
                });
            }
            None => {
                metric_column(ui, col_w * 2. + 8., |ui| muted(ui, "No Signal runtime."));
            }
        }
        metric_column(ui, col_w, |ui| bridge_card(ui, view));
    });
}

fn metric_column(ui: &mut Ui, width: f32, body: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(Vec2::new(width, 0.), Layout::top_down(Align::Min), |ui| {
        ui.set_min_width(width);
        ui.set_max_width(width);
        Frame::new()
            .fill(SURFACE)
            .stroke(Stroke::new(1., BORDER))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_min_width((width - 22.).max(120.));
                body(ui);
            });
    });
}

fn graph_card(ui: &mut Ui, sig: &SignalDiagnosticsView) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Signal Graph").size(12.).strong().color(ACCENT));
        chip(ui, &sig.profile, GREEN.gamma_multiply(0.16), GREEN.gamma_multiply(0.6), GREEN);
    });
    ui.add_space(4.);
    let nodes = format!(
        "{} active · {} clean · {} stale · {} dirty",
        sig.active_nodes, sig.clean_nodes, sig.stale_nodes, sig.dirty_nodes
    );
    kv(ui, "Nodes", &nodes);
    kv(ui, "Dependency edges", &sig.dependency_edges.to_string());
    kv(ui, "Subscriber edges", &sig.subscriber_edges.to_string());
    kv(ui, "Arena / Tombstones", &format!("{} / {}", sig.arena_capacity, sig.tombstones));
    kv(ui, "Partition interner", &sig.partition_interner.to_string());
}

fn reactivity_card(ui: &mut Ui, sig: &SignalDiagnosticsView) {
    ui.label(RichText::new("Reactivity Metrics").size(12.).strong().color(ACCENT));
    ui.add_space(4.);
    kv(ui, "Eval calls", &sig.eval_calls.to_string());
    kv(ui, "Evaluated / Recomputed", &format!("{} / {}", sig.nodes_evaluated, sig.nodes_recomputed));
    kv(ui, "Memo hits / misses", &format!("{} / {}", sig.memo_hits, sig.memo_misses));
    kv(ui, "Invalidation visited", &sig.inv_nodes_visited.to_string());
    kv(ui, "Txns commit / rollback", &format!("{} / {}", sig.txn_commits, sig.txn_rollbacks));
    kv(ui, "Plans / Stages", &format!("{} / {}", sig.plans_built, sig.stages_executed));
    kv(ui, "Checkpoint flushes", &sig.checkpoint_flushes.to_string());
    kv(ui, "Parallel admission", &sig.parallel_admission);
}

fn bridge_card(ui: &mut Ui, view: &IndexesView) {
    ui.label(RichText::new("Bridge Last Explanations").size(12.).strong().color(ACCENT));
    ui.add_space(4.);
    let entries = [
        ("Last action", &view.bridge_action),
        ("Last route", &view.bridge_route),
        ("Last evaluation", &view.bridge_evaluation),
    ];
    if entries.iter().all(|(_, item)| item.is_none()) {
        chip(ui, "No Bridge explanations recorded yet", BACKGROUND, BORDER, MUTED);
        ui.add_space(4.);
        muted(ui, "Recorded when Bridge dispatches an action, route, or historical evaluation.");
        return;
    }
    for (label, item) in entries {
        ui.label(RichText::new(label).size(11.).strong().color(TEXT));
        match item {
            Some(text) => {
                ui.label(RichText::new(text).monospace().size(10.5).color(MUTED));
            }
            None => muted(ui, "none recorded"),
        }
        ui.add_space(3.);
    }
}
