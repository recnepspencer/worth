//! Compact Chrome-DevTools non-truncating chips, action buttons, and underline tabs.
use spenstar_ui::egui::{
    Color32, CornerRadius, Frame, Label, Margin, Pos2, Response, RichText, Sense, Stroke,
    TextWrapMode, Ui,
};

use super::chrome::{ACCENT, AMBER, BORDER, GREEN, MUTED, RED, SURFACE, TEXT};

/// A non-truncating pill chip rendered with `Label::extend()`.
pub fn chip(ui: &mut Ui, label: &str, fill: Color32, stroke: Color32, fg: Color32) -> Response {
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1., stroke))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.add(Label::new(RichText::new(label).size(11.).strong().color(fg)).extend())
        })
        .response
}

/// Compact non-truncating clickable chip button (for toolbar controls, `As-Of`, `⇄`, `⊘ Clear`).
pub fn chip_button(ui: &mut Ui, label: &str, active: bool) -> bool {
    let (fill, stroke, fg) = match active {
        true => (ACCENT.gamma_multiply(0.24), ACCENT, ACCENT),
        false => (SURFACE, BORDER, TEXT),
    };
    let response = Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1., stroke))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.add(
                Label::new(RichText::new(label).size(11.).color(fg))
                    .wrap_mode(TextWrapMode::Extend)
                    .selectable(false),
            )
        })
        .response;
    ui.interact(response.rect, response.id.with("btn"), Sense::click())
        .on_hover_cursor(spenstar_ui::egui::CursorIcon::PointingHand)
        .clicked()
}

/// Compact clickable danger/amber/ghost chip button.
pub fn toned_button(ui: &mut Ui, label: &str, color: Color32) -> bool {
    let response = Frame::new()
        .fill(color.gamma_multiply(0.16))
        .stroke(Stroke::new(1., color.gamma_multiply(0.7)))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.add(
                Label::new(RichText::new(label).size(11.).strong().color(color))
                    .wrap_mode(TextWrapMode::Extend)
                    .selectable(false),
            )
        })
        .response;
    ui.interact(response.rect, response.id.with("tbtn"), Sense::click())
        .on_hover_cursor(spenstar_ui::egui::CursorIcon::PointingHand)
        .clicked()
}

/// Chrome-DevTools-style compact underline tab bar with optional count pills.
pub fn underline_tabs(ui: &mut Ui, items: &[(&str, Option<usize>)], active: usize) -> Option<usize> {
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.;
        for (index, (label, count)) in items.iter().enumerate() {
            if draw_tab(ui, label, *count, index == active) && index != active {
                picked = Some(index);
            }
        }
    });
    picked
}

fn draw_tab(ui: &mut Ui, label: &str, count: Option<usize>, active: bool) -> bool {
    let fg = if active { TEXT } else { MUTED };
    let response = Frame::new()
        .inner_margin(Margin::symmetric(6, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                let text = RichText::new(label).size(11.5).color(fg);
                let text = if active { text.strong() } else { text };
                ui.add(Label::new(text).wrap_mode(TextWrapMode::Extend).selectable(false));
                if let Some(n) = count {
                    let count_fg = if active { ACCENT } else { MUTED };
                    Frame::new()
                        .fill(SURFACE)
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(4, 0))
                        .show(ui, |ui| {
                            ui.add(
                                Label::new(RichText::new(n.to_string()).size(10.).color(count_fg))
                                    .wrap_mode(TextWrapMode::Extend)
                                    .selectable(false),
                            );
                        });
                }
            });
        })
        .response;
    if active {
        let rect = response.rect;
        let y = rect.bottom() + 1.;
        ui.painter().line_segment(
            [Pos2::new(rect.left() + 2., y), Pos2::new(rect.right() - 2., y)],
            Stroke::new(2., ACCENT),
        );
    }
    ui.interact(response.rect, response.id.with(("tab", label)), Sense::click())
        .on_hover_cursor(spenstar_ui::egui::CursorIcon::PointingHand)
        .clicked()
}

pub fn live_chip(ui: &mut Ui) {
    chip(ui, "● LIVE", GREEN.gamma_multiply(0.16), GREEN.gamma_multiply(0.6), GREEN);
}

pub fn as_of_chip(ui: &mut Ui, ordinal: u64) {
    let label = format!("● AS-OF #{ordinal}");
    chip(ui, &label, AMBER.gamma_multiply(0.18), AMBER, AMBER);
}

pub fn branch_chip(ui: &mut Ui, branch: &str) {
    chip(ui, branch, SURFACE, BORDER, TEXT);
}

pub fn danger_chip(ui: &mut Ui, label: &str) {
    chip(ui, label, RED.gamma_multiply(0.18), RED, RED);
}
