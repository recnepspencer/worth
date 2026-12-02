//! The Data Explorer tab: entity sidebar (`✓` / `⊘`), optional amber Time-Travel
//! banner, inline `Filter rows...` search bar, compact entity table, and a
//! 2-column bottom inspector (Selected Record Fields 44% | 1-Hop Ego-Graph 56%).
mod ego;
mod record_card;

use std::collections::BTreeSet;

use spenstar_ui::egui::{
    Align, CornerRadius, Frame, Grid, Layout, Margin, RichText, ScrollArea, Stroke, TextEdit, Ui,
    Vec2,
};
use spenstar_ui::feedback::Tone;

use worth_query_host::facade::inspect::{DynamicEntityPage, DynamicEntityRow};

use super::chips::{chip_button, toned_button};
use super::chrome::{ACCENT, AMBER, GREEN, MUTED};
use super::intent::Intent;
use super::layout::split_panes_sized;
use super::widgets::{clip, field_label, muted, notice, section};
use crate::capture::{field_value_text, row_matches_filter, DataView};
use crate::state::Selection;

const SIDEBAR_WIDTH: f32 = 160.;
const CELL_CHARS: usize = 36;

pub(crate) fn draw(
    ui: &mut Ui,
    view: &DataView,
    selection: &Selection,
    intents: &mut Vec<Intent>,
) {
    let height = ui.available_height().max(160.);
    let right_w = (ui.available_width() - SIDEBAR_WIDTH - 14.).max(280.);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.;
        sidebar_pane(ui, view, height, intents);
        ui.separator();
        main_pane(ui, view, selection, Vec2::new(right_w, height), intents);
    });
}

fn sidebar_pane(ui: &mut Ui, view: &DataView, height: f32, intents: &mut Vec<Intent>) {
    let size = Vec2::new(SIDEBAR_WIDTH, height);
    ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
        ui.set_min_width(SIDEBAR_WIDTH);
        ui.set_max_width(SIDEBAR_WIDTH);
        ScrollArea::vertical()
            .id_salt("data_sidebar")
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                section(ui, "Entities");
                for probe in &view.probes {
                    let mark = if probe.disclosed() { "✓" } else { "⊘" };
                    let color = if probe.disclosed() { GREEN } else { MUTED };
                    let text = RichText::new(format!("{mark} {}", probe.entity)).color(color);
                    let picked = view.entity.as_deref() == Some(probe.entity.as_str());
                    if ui.selectable_label(picked, text).clicked() && !picked {
                        intents.push(Intent::SelectEntity(probe.entity.clone()));
                    }
                }
            });
    });
}

fn main_pane(
    ui: &mut Ui,
    view: &DataView,
    selection: &Selection,
    size: Vec2,
    intents: &mut Vec<Intent>,
) {
    ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
        ui.set_min_width(size.x);
        ui.set_max_width(size.x);
        if let Some(commit) = view.as_of {
            time_travel_banner(ui, commit.ordinal(), intents);
        }
        if let Some(Err(denial)) = &view.basis {
            notice(ui, "SNAPSHOT REFUSED", Tone::Danger, denial);
        }
        let table_h = if view.as_of.is_some() {
            (size.y * 0.34).clamp(100., 132.)
        } else {
            (size.y * 0.39).clamp(110., 154.)
        };
        match &view.page {
            Some(Ok(page)) => page_section(ui, view, page, selection, table_h, intents),
            Some(Err(denial)) => notice(ui, "⊘ NOT DISCLOSED", Tone::Warning, &format!("{denial:?}")),
            None => muted(ui, "No entity picked."),
        }
        ui.add_space(4.);
        ui.separator();
        let bottom_h = ui.available_height().max(115.);
        split_panes_sized(
            ui,
            "data_inspector",
            0.44,
            bottom_h,
            intents,
            |ui, intents| record_card::draw(ui, view, selection, intents),
            |ui, intents| ego::draw(ui, view.neighborhood.as_ref(), intents),
        );
    });
}

fn time_travel_banner(ui: &mut Ui, ordinal: u64, intents: &mut Vec<Intent>) {
    Frame::new()
        .fill(AMBER.gamma_multiply(0.16))
        .stroke(Stroke::new(1., AMBER))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                let text = format!("● AS-OF COMMIT #{ordinal} · READ-ONLY SNAPSHOT");
                ui.label(RichText::new(text).size(11.5).strong().color(AMBER));
                if toned_button(ui, "Return to Live", AMBER) {
                    intents.push(Intent::ReturnToLive);
                }
            });
        });
    ui.add_space(4.);
}

fn page_section(
    ui: &mut Ui,
    view: &DataView,
    page: &DynamicEntityPage,
    selection: &Selection,
    table_h: f32,
    intents: &mut Vec<Intent>,
) {
    let filtered: Vec<&DynamicEntityRow> = page
        .rows
        .iter()
        .filter(|row| row_matches_filter(row, &selection.data_filter))
        .collect();
    page_header(ui, view, page, filtered.len(), &selection.data_filter, intents);
    ui.add_space(3.);
    ScrollArea::both()
        .id_salt(("data_table_scroll", &page.entity))
        .max_height(table_h)
        .auto_shrink([false, true])
        .show(ui, |ui| page_grid(ui, page, &filtered, selection.focus.as_ref(), intents));
}

fn page_header(
    ui: &mut Ui,
    view: &DataView,
    page: &DynamicEntityPage,
    matching: usize,
    filter: &str,
    intents: &mut Vec<Intent>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.;
        let count_str = if filter.trim().is_empty() {
            format!("{} rows", page.rows.len())
        } else {
            format!("{matching} / {} rows", page.rows.len())
        };
        let title = format!("{} · page {} · {count_str}", page.entity, view.page_number);
        ui.label(RichText::new(title).size(12.).strong());
        let mut query = filter.to_owned();
        let edit = TextEdit::singleline(&mut query)
            .hint_text("Filter rows...")
            .desired_width(165.);
        if ui.add(edit).changed() {
            intents.push(Intent::DataFilter(query));
        }
        if !filter.is_empty() && chip_button(ui, "×", false) {
            intents.push(Intent::DataFilter(String::new()));
        }
        if let Some(Ok(commit)) = &view.basis {
            ui.label(RichText::new(format!("commit #{}", commit.ordinal())).monospace().size(10.5).color(MUTED));
        }
        if view.page_number > 1 && chip_button(ui, "◀ Prev", false) {
            intents.push(Intent::PreviousPage);
        }
        if let Some(cursor) = &page.next_cursor
            && chip_button(ui, "Next ▶", false)
        {
            intents.push(Intent::NextPage(cursor.clone()));
        }
    });
}

fn page_grid(
    ui: &mut Ui,
    page: &DynamicEntityPage,
    rows: &[&DynamicEntityRow],
    focus: Option<&(String, String)>,
    intents: &mut Vec<Intent>,
) {
    if rows.is_empty() {
        return muted(ui, "No rows match the current filter.");
    }
    let columns: BTreeSet<&(String, String)> = page.rows.iter().flat_map(|r| r.fields.keys()).collect();
    Grid::new(("data_page", &page.entity)).striped(true).spacing([12., 3.]).show(ui, |ui| {
        ui.label(RichText::new("key").size(11.).strong().color(MUTED));
        for (aspect, field) in &columns {
            let label = field_label(aspect, field, columns.iter().map(|(_, f)| f.as_str()));
            ui.label(RichText::new(label).size(11.).strong().color(MUTED))
                .on_hover_text(format!("{aspect}.{field}"));
        }
        ui.end_row();
        for row in rows {
            let active = focus.is_some_and(|(e, k)| e == &row.entity && k == &row.key);
            let key = RichText::new(&row.key).monospace().size(11.5).color(ACCENT);
            if ui.selectable_label(active, key).clicked() {
                intents.push(Intent::FocusRecord(row.entity.clone(), row.key.clone()));
            }
            for column in &columns {
                let text = row.fields.get(*column).map_or_else(String::new, field_value_text);
                let cell = ui.label(RichText::new(clip(&text, CELL_CHARS)).size(11.).monospace());
                if text.chars().count() > CELL_CHARS {
                    cell.on_hover_text(text);
                }
            }
            ui.end_row();
        }
    });
}
