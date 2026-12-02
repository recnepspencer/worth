//! 1-Hop Ego-Graph card: centered focused node with clickable incoming `←` and
//! outgoing `→` neighbor cards and edge relation pills.
use spenstar_ui::egui::{
    Align, CornerRadius, CursorIcon, Frame, Layout, Margin, RichText, Sense, Stroke, Ui, Vec2,
};
use spenstar_ui::feedback::Tone;

use worth_query_host::facade::inspect::{DynamicEdge, DynamicNeighborhood, InspectDenial};

use super::super::chips::chip;
use super::super::chrome::{ACCENT, BACKGROUND, BORDER, GREEN, MUTED, SURFACE, TEXT};
use super::super::intent::Intent;
use super::super::widgets::{badge, muted, notice};

pub(super) fn draw(
    ui: &mut Ui,
    neighborhood: Option<&Result<DynamicNeighborhood, InspectDenial>>,
    intents: &mut Vec<Intent>,
) {
    let hood = match neighborhood {
        None => return muted(ui, "Click a key to center the 1-hop ego-graph."),
        Some(Err(denial)) => return notice(ui, "⊘ NOT DISCLOSED", Tone::Warning, &format!("{denial:?}")),
        Some(Ok(hood)) => hood,
    };
    Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1., BORDER))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(9, 7))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ego_header(ui, hood);
            ui.add_space(6.);
            ego_columns(ui, hood, intents);
        });
}

fn ego_header(ui: &mut Ui, hood: &DynamicNeighborhood) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("1-Hop Ego-Graph").size(11.5).strong().color(TEXT));
        let in_lbl = format!("← {} in", hood.incoming.len());
        let out_lbl = format!("→ {} out", hood.outgoing.len());
        chip(ui, &in_lbl, BACKGROUND, BORDER, MUTED);
        chip(ui, &out_lbl, BACKGROUND, BORDER, MUTED);
        if hood.truncated {
            badge(ui, "truncated", Tone::Warning);
        }
    });
}

fn ego_columns(ui: &mut Ui, hood: &DynamicNeighborhood, intents: &mut Vec<Intent>) {
    let total = ui.available_width().max(260.);
    let side_w = ((total - 16.) * 0.35).max(80.);
    let center_w = (total - side_w * 2. - 16.).max(80.);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.;
        side_column(ui, side_w, "Incoming ←", &hood.incoming, false, intents);
        center_node(ui, center_w, &hood.entity, &hood.key);
        side_column(ui, side_w, "Outgoing →", &hood.outgoing, true, intents);
    });
}

fn side_column(
    ui: &mut Ui,
    width: f32,
    heading: &str,
    edges: &[DynamicEdge],
    outgoing: bool,
    intents: &mut Vec<Intent>,
) {
    ui.allocate_ui_with_layout(Vec2::new(width, 0.), Layout::top_down(Align::Min), |ui| {
        ui.set_min_width(width);
        ui.set_max_width(width);
        ui.label(RichText::new(heading).size(10.5).strong().color(MUTED));
        ui.add_space(2.);
        if edges.is_empty() {
            return muted(ui, "none");
        }
        for edge in edges {
            neighbor_card(ui, edge, outgoing, intents);
        }
    });
}

fn center_node(ui: &mut Ui, width: f32, entity: &str, key: &str) {
    ui.allocate_ui_with_layout(Vec2::new(width, 0.), Layout::top_down(Align::Center), |ui| {
        ui.set_min_width(width);
        ui.set_max_width(width);
        ui.add_space(16.);
        Frame::new()
            .fill(ACCENT.gamma_multiply(0.14))
            .stroke(Stroke::new(2., ACCENT))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(8, 8))
            .show(ui, |ui| {
                ui.set_min_width((width - 18.).max(60.));
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("● FOCUSED").size(9.5).strong().color(ACCENT));
                    ui.label(RichText::new(entity).size(10.5).color(MUTED));
                    ui.label(RichText::new(key).monospace().size(12.).strong().color(TEXT));
                });
            });
    });
}

fn neighbor_card(ui: &mut Ui, edge: &DynamicEdge, outgoing: bool, intents: &mut Vec<Intent>) {
    let (entity, key, arrow, color) = match outgoing {
        true => (&edge.target_entity, &edge.target_key, "→", GREEN),
        false => (&edge.source_entity, &edge.source_key, "←", ACCENT),
    };
    let response = Frame::new()
        .fill(BACKGROUND)
        .stroke(Stroke::new(1., BORDER))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(6, 3))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                let rel = format!("{arrow} {}", edge.relation);
                chip(ui, &rel, color.gamma_multiply(0.14), color.gamma_multiply(0.55), color);
                ui.label(RichText::new(format!("{entity}:{key}")).monospace().size(10.5).color(TEXT));
            });
        })
        .response;
    ui.add_space(3.);
    let click = ui
        .interact(response.rect, response.id.with((&edge.relation, key)), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    if click.clicked() {
        intents.push(Intent::FocusRecord(entity.clone(), key.clone()));
    }
}
