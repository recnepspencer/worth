//! Split-pane and scrollable container helpers for Chrome-DevTools-style tabs.
use spenstar_ui::egui::{Align, Layout, ScrollArea, Ui, Vec2};

/// Draws a 2-column horizontal split occupying the full remaining height,
/// threading `&mut C` (e.g. intents) sequentially to both panes.
pub(crate) fn split_panes<C>(
    ui: &mut Ui,
    id: &str,
    left_fraction: f32,
    ctx: &mut C,
    left: impl FnOnce(&mut Ui, &mut C),
    right: impl FnOnce(&mut Ui, &mut C),
) {
    let height = ui.available_height().max(120.);
    split_panes_sized(ui, id, left_fraction, height, ctx, left, right);
}

/// Draws a 2-column horizontal split bounded to `height`, with independent
/// vertical scrolling in each pane.
pub(crate) fn split_panes_sized<C>(
    ui: &mut Ui,
    id: &str,
    left_fraction: f32,
    height: f32,
    ctx: &mut C,
    left: impl FnOnce(&mut Ui, &mut C),
    right: impl FnOnce(&mut Ui, &mut C),
) {
    let total_w = ui.available_width().max(260.);
    let left_w = (total_w * left_fraction).clamp(120., (total_w - 134.).max(120.));
    let right_w = (total_w - left_w - 14.).max(120.);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.;
        pane(ui, (id, "L"), Vec2::new(left_w, height), |ui| left(ui, ctx));
        ui.separator();
        pane(ui, (id, "R"), Vec2::new(right_w, height), |ui| right(ui, ctx));
    });
}

fn pane(ui: &mut Ui, id: (&str, &str), size: Vec2, body: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
        ui.set_min_width(size.x);
        ui.set_max_width(size.x);
        ScrollArea::vertical()
            .id_salt(id)
            .max_height(size.y)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(size.x - 10.);
                body(ui);
            });
    });
}

/// A full-remaining-height vertical scroll container for single-column tabs.
pub(crate) fn scroll_body(ui: &mut Ui, id: &str, body: impl FnOnce(&mut Ui)) {
    let height = ui.available_height().max(120.);
    ScrollArea::vertical()
        .id_salt(id)
        .max_height(height)
        .auto_shrink([false, false])
        .show(ui, body);
}
