//! One dark GitHub/VS Code-style hunk card per record: a header bar with
//! its change chips, then `-` red, `+` green, muted context and `<` / `>`
//! conflict rows, each with a tinted gutter and a right-aligned badge.
use spenstar_ui::egui::{
    vec2, Align, Color32, CornerRadius, Direction, Frame, Label, Layout, Margin, RichText, Sense,
    Stroke, Ui, UiBuilder,
};

use super::super::chips::chip;
use super::super::chrome::{BORDER, GREEN, MUTED, RED, TEXT};
use super::rows::{lines, Sides};
use super::text::{hunk_parts, tally};
use crate::capture::branches::EntityHunk;

const HEADER: Color32 = Color32::from_rgb(0x1B, 0x1F, 0x27);
const BODY: Color32 = Color32::from_rgb(0x16, 0x1B, 0x22);
const LINE_H: f32 = 22.;
const GUTTER_W: f32 = 22.;
const FIELD_W: f32 = 128.;

/// How a diff row is tinted and signed.
#[derive(Clone, Copy)]
pub(super) enum Tint {
    Context,
    Removed,
    Added,
    /// The target's side of a conflict, in its lane color.
    Ours(Color32),
    /// The source's side of a conflict, in its lane color.
    Theirs(Color32),
}

impl Tint {
    fn colors(self) -> (Color32, Color32, &'static str) {
        match self {
            Self::Context => (Color32::TRANSPARENT, MUTED, " "),
            Self::Removed => (Color32::from_rgba_unmultiplied(248, 81, 73, 36), RED, "-"),
            Self::Added => (Color32::from_rgba_unmultiplied(46, 160, 67, 38), GREEN, "+"),
            Self::Ours(lane) => (soft(lane), lane, "<"),
            Self::Theirs(lane) => (soft(lane), lane, ">"),
        }
    }
}

fn soft(lane: Color32) -> Color32 {
    Color32::from_rgba_unmultiplied(lane.r(), lane.g(), lane.b(), 34)
}

/// `sides` names the target and the source and their lane colors.
pub(super) fn card(ui: &mut Ui, hunk: &EntityHunk, sides: &Sides<'_>) {
    Frame::new()
        .fill(BODY)
        .stroke(Stroke::new(1., BORDER))
        .corner_radius(CornerRadius::same(6))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.;
            header(ui, hunk);
            ui.add_space(3.);
            lines(ui, hunk, sides);
            ui.add_space(4.);
        });
    ui.add_space(8.);
}

fn header(ui: &mut Ui, hunk: &EntityHunk) {
    Frame::new()
        .fill(HEADER)
        .corner_radius(CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 })
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.;
                ui.label(RichText::new(&hunk.kind).size(11.5).color(MUTED));
                ui.label(RichText::new("·").size(11.5).color(MUTED));
                ui.label(RichText::new(&hunk.key).monospace().size(12.).strong().color(TEXT));
                match hunk.change_label.as_str() {
                    "Created" => {
                        ui.label(RichText::new("created").size(11.).color(GREEN));
                    }
                    "Deleted" => {
                        ui.label(RichText::new("deleted").size(11.).color(RED));
                    }
                    _ => {}
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| tally(ui, &hunk_parts(hunk)));
            });
        });
}

/// What a row says on its right: quiet colored text, or the one boxed
/// alert where a person must act.
pub(super) enum Mark {
    Text(String, Color32),
    Alert(String, Color32),
}

impl Mark {
    fn width(&self) -> f32 {
        match self {
            Self::Text(text, _) => text.chars().count() as f32 * 6.2 + 10.,
            Self::Alert(text, _) => text.chars().count() as f32 * 6.6 + 28.,
        }
    }
}

/// One tinted diff row: gutter sign, field name, `value`, then `marks`
/// right-aligned, the first rightmost.
pub(super) fn row(ui: &mut Ui, tint: Tint, field: &str, marks: &[Mark], value: impl FnOnce(&mut Ui)) {
    let (fill, sign_color, sign) = tint.colors();
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, LINE_H), Sense::hover());
    ui.painter().rect_filled(rect, 0, fill);
    let gutter = rect.with_max_x(rect.left() + GUTTER_W);
    ui.painter().rect_filled(gutter, 0, fill.gamma_multiply(1.6));
    let layout = Layout::left_to_right(Align::Center);
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect).layout(layout));
    child.spacing_mut().item_spacing.x = 8.;
    let centered = Layout::centered_and_justified(Direction::LeftToRight);
    child.allocate_ui_with_layout(vec2(GUTTER_W, LINE_H), centered, |ui| {
        ui.label(RichText::new(sign).monospace().size(12.).strong().color(sign_color));
    });
    child.allocate_ui_with_layout(vec2(FIELD_W, LINE_H), Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_width(FIELD_W);
        ui.add(Label::new(RichText::new(field).monospace().size(11.5).color(MUTED)).truncate());
    });
    let value_w = (child.available_width() - 8. - marks.iter().map(Mark::width).sum::<f32>()).max(40.);
    child.allocate_ui_with_layout(vec2(value_w, LINE_H), Layout::left_to_right(Align::Center), value);
    child.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 10.;
        ui.add_space(4.);
        for mark in marks {
            match mark {
                Mark::Text(text, color) => {
                    ui.label(RichText::new(text).size(10.5).color(*color));
                }
                Mark::Alert(text, color) => {
                    chip(ui, text, color.gamma_multiply(0.14), color.gamma_multiply(0.55), *color);
                }
            }
        }
    });
}
