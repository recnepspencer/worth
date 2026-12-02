//! Selected Record Fields card: full unclipped vertical key-value view of every
//! `(aspect, field)` on the focused row so long Notes/Titles read cleanly.
use spenstar_ui::egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};

use worth_query_host::facade::inspect::DynamicEntityRow;

use super::super::chips::chip_button;
use super::super::chrome::{ACCENT, BORDER, MUTED, SURFACE, TEXT};
use super::super::intent::Intent;
use super::super::widgets::{field_label, muted};
use crate::capture::{field_value_text, DataView};
use crate::state::Selection;

pub(super) fn draw(
    ui: &mut Ui,
    view: &DataView,
    selection: &Selection,
    intents: &mut Vec<Intent>,
) {
    let Some((focus_entity, focus_key)) = &selection.focus else {
        return muted(ui, "Click a record key to inspect all of its fields.");
    };
    let page = view.page.as_ref().and_then(|res| res.as_ref().ok());
    let row = page.and_then(|p| {
        p.rows.iter().find(|r| &r.entity == focus_entity && &r.key == focus_key)
    });
    Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1., BORDER))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(9, 7))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            header(ui, focus_entity, focus_key, row.is_none(), intents);
            ui.add_space(4.);
            match row {
                Some(row) => field_list(ui, row),
                None => muted(
                    ui,
                    format!("Focused record belongs to {focus_entity}. Open its table to inspect fields."),
                ),
            }
        });
}

fn header(
    ui: &mut Ui,
    entity: &str,
    key: &str,
    other_entity: bool,
    intents: &mut Vec<Intent>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Selected Record").size(11.5).strong().color(TEXT));
        ui.label(RichText::new(format!("{entity}:{key}")).monospace().size(11.5).strong().color(ACCENT));
        if other_entity && chip_button(ui, &format!("Open {entity}"), false) {
            intents.push(Intent::SelectEntity(entity.to_owned()));
            intents.push(Intent::FocusRecord(entity.to_owned(), key.to_owned()));
        }
    });
}

fn field_list(ui: &mut Ui, row: &DynamicEntityRow) {
    if row.fields.is_empty() {
        return muted(ui, "No disclosed fields on this record.");
    }
    for ((aspect, field), value) in &row.fields {
        let name = field_label(aspect, field, row.fields.keys().map(|(_, f)| f.as_str()));
        let text = field_value_text(value);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            ui.label(RichText::new(format!("{name}:")).size(11.).strong().color(MUTED))
                .on_hover_text(format!("{aspect}.{field}"));
            ui.label(RichText::new(text).size(11.).monospace().color(TEXT));
        });
    }
}
