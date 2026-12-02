//! Small shared pieces every tab draws with.
use spenstar_ui::display::{Badge, BadgeVariant};
use spenstar_ui::egui::{Color32, Frame, Grid, Margin, RichText, Sense, Stroke, Ui, Vec2};
use spenstar_ui::feedback::Tone;
use spenstar_ui::Theme;

pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(8.);
    ui.label(RichText::new(title).size(12.5).strong());
    ui.add_space(3.);
}

pub fn muted(ui: &mut Ui, text: impl Into<String>) {
    let color = Theme::current(ui.ctx()).colors.text_muted;
    ui.label(RichText::new(text).size(11.5).color(color));
}

pub fn badge(ui: &mut Ui, label: &str, tone: Tone) {
    Badge { tone, ..Badge::new(label) }.show(ui);
}

pub fn solid(ui: &mut Ui, label: &str, tone: Tone) {
    Badge { tone, variant: BadgeVariant::Solid, ..Badge::new(label) }.show(ui);
}

pub fn outline(ui: &mut Ui, label: &str, tone: Tone) {
    Badge { tone, variant: BadgeVariant::Outline, ..Badge::new(label) }.show(ui);
}

pub fn kv(ui: &mut Ui, key: &str, value: &str) {
    let c = Theme::current(ui.ctx()).colors;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(format!("{key}:")).size(11.5).color(c.text_secondary));
        ui.label(RichText::new(value).size(11.5).monospace().color(c.text_primary));
    });
}

pub fn kv_hover(ui: &mut Ui, key: &str, value: &str, hover: &str) {
    let c = Theme::current(ui.ctx()).colors;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(format!("{key}:")).size(11.5).color(c.text_secondary));
        ui.label(RichText::new(value).size(11.5).monospace().color(c.text_primary))
            .on_hover_text(hover);
    });
}

pub fn card(ui: &mut Ui, danger: bool, body: impl FnOnce(&mut Ui)) {
    let c = Theme::current(ui.ctx()).colors;
    let (fill, stroke) = if danger { (c.danger.soft, c.danger.ring) } else { (c.surface, c.border) };
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1., stroke))
        .corner_radius(6)
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            body(ui);
        });
    ui.add_space(6.);
}

/// A notice drawn where withheld or refused data would be.
pub fn notice(ui: &mut Ui, tag: &str, tone: Tone, text: &str) {
    card(ui, tone == Tone::Danger, |ui| {
        ui.horizontal_wrapped(|ui| {
            solid(ui, tag, tone);
            ui.label(RichText::new(text).size(11.5));
        });
    });
}

/// A striped header + rows table of plain text cells.
pub fn table(ui: &mut Ui, id: &str, header: &[&str], rows: &[Vec<String>]) {
    let c = Theme::current(ui.ctx()).colors;
    Grid::new(id).striped(true).spacing([14., 4.]).show(ui, |ui| {
        for title in header {
            ui.label(RichText::new(*title).size(11.).strong().color(c.text_secondary));
        }
        ui.end_row();
        for row in rows {
            for cell in row {
                ui.label(RichText::new(cell).size(11.5).monospace());
            }
            ui.end_row();
        }
    });
}

/// A horizontal bar `fraction` of `width` long.
pub fn bar(ui: &mut Ui, fraction: f32, width: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 8.), Sense::hover());
    let c = Theme::current(ui.ctx()).colors;
    ui.painter().rect_filled(rect, 2., c.surface_secondary);
    let mut filled = rect;
    filled.set_width((width * fraction.clamp(0., 1.)).max(2.));
    ui.painter().rect_filled(filled, 2., color);
}

pub fn yes(on: bool) -> String {
    if on { "yes".into() } else { "—".into() }
}

/// A field's name, qualified by its aspect's leading digest characters only
/// where another shown field shares the name.
pub fn field_label<'a>(aspect: &str, name: &str, shown: impl IntoIterator<Item = &'a str>) -> String {
    match shown.into_iter().filter(|other| *other == name).count() > 1 {
        true => format!("{name} @{}", aspect.get(..6).unwrap_or(aspect)),
        false => name.to_owned(),
    }
}

/// `text` cut to `max` characters with an ellipsis, for a table cell.
pub fn clip(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}
