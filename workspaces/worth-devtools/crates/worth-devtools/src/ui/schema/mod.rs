//! The Schema tab: left entity/relation/invariant/index navigator, interactive
//! dark ER graph, and tabbed bottom inspector (`Fields` | `Operations Impact` |
//! `Invariants & Indexes`) with count badges.
mod graph;
mod impact;
mod inspector;
mod rules;

use spenstar_ui::egui::{Align, Layout, RichText, ScrollArea, Ui, Vec2};

use worth_query_host::facade::diagnostics::SchemaCatalog;

use super::chips::underline_tabs;
use super::chrome::MUTED;
use super::intent::Intent;
use super::widgets::section;
use crate::state::{SchemaSubTab, Selection};

const NAVIGATOR_WIDTH: f32 = 190.;

pub(crate) fn draw(
    ui: &mut Ui,
    schema: &SchemaCatalog,
    selection: &Selection,
    intents: &mut Vec<Intent>,
) {
    let focus = selection
        .schema_focus
        .as_deref()
        .or_else(|| schema.entities.first().map(|e| e.name.as_str()))
        .unwrap_or_default();
    let height = ui.available_height().max(140.);
    let right_w = (ui.available_width() - NAVIGATOR_WIDTH - 14.).max(260.);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.;
        nav_pane(ui, schema, focus, height, intents);
        ui.separator();
        main_pane(ui, schema, focus, selection.schema_subtab, Vec2::new(right_w, height), intents);
    });
}

fn nav_pane(
    ui: &mut Ui,
    schema: &SchemaCatalog,
    focus: &str,
    height: f32,
    intents: &mut Vec<Intent>,
) {
    let size = Vec2::new(NAVIGATOR_WIDTH, height);
    ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
        ui.set_min_width(NAVIGATOR_WIDTH);
        ui.set_max_width(NAVIGATOR_WIDTH);
        ScrollArea::vertical()
            .id_salt("schema_nav")
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| navigator(ui, schema, focus, intents));
    });
}

fn main_pane(
    ui: &mut Ui,
    schema: &SchemaCatalog,
    focus: &str,
    subtab: SchemaSubTab,
    size: Vec2,
    intents: &mut Vec<Intent>,
) {
    ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
        ui.set_min_width(size.x);
        ui.set_max_width(size.x);
        let title = format!(
            "{} / {} v{}.{}",
            schema.schema_owner, schema.schema_name, schema.major, schema.minor
        );
        ui.label(RichText::new(title).monospace().size(11.).color(MUTED));
        graph::draw(ui, schema, focus, intents);
        subtab_bar(ui, schema, focus, subtab, intents);
        ui.add_space(4.);
        let remaining = ui.available_height().max(80.);
        ScrollArea::vertical()
            .id_salt("schema_inspector_body")
            .max_height(remaining)
            .auto_shrink([false, false])
            .show(ui, |ui| match subtab {
                SchemaSubTab::Fields => inspector::draw(ui, schema, focus),
                SchemaSubTab::Impact => impact::draw(ui, schema, focus),
                SchemaSubTab::RulesAndIndexes => rules::draw(ui, schema, focus),
            });
    });
}

fn subtab_bar(
    ui: &mut Ui,
    schema: &SchemaCatalog,
    focus: &str,
    active: SchemaSubTab,
    intents: &mut Vec<Intent>,
) {
    let fields_n = inspector::field_count(schema, focus);
    let impact_n = impact::count(schema, focus);
    let rules_n = rules::count(schema, focus);
    let items = [
        ("Fields", Some(fields_n)),
        ("Operations Impact", Some(impact_n)),
        ("Invariants & Indexes", Some(rules_n)),
    ];
    let idx = match active {
        SchemaSubTab::Fields => 0,
        SchemaSubTab::Impact => 1,
        SchemaSubTab::RulesAndIndexes => 2,
    };
    if let Some(next) = underline_tabs(ui, &items, idx) {
        let picked = match next {
            0 => SchemaSubTab::Fields,
            1 => SchemaSubTab::Impact,
            _ => SchemaSubTab::RulesAndIndexes,
        };
        intents.push(Intent::SchemaSubTab(picked));
    }
    ui.separator();
}

fn navigator(ui: &mut Ui, schema: &SchemaCatalog, focus: &str, intents: &mut Vec<Intent>) {
    section(ui, "Entities");
    for entity in &schema.entities {
        let label = format!("■ {}", entity.name);
        if ui.selectable_label(entity.name == focus, label).clicked() {
            intents.push(Intent::SchemaFocus(entity.name.clone()));
        }
    }
    section(ui, "Relations");
    for relation in &schema.relations {
        let label = format!("→ {}", relation.name);
        if ui.selectable_label(relation.name == focus, label).clicked() {
            intents.push(Intent::SchemaFocus(relation.name.clone()));
        }
    }
    section(ui, "Invariants");
    for invariant in &schema.invariants {
        ui.label(RichText::new(format!("◆ {}", invariant.name)).size(11.5).color(MUTED));
    }
    section(ui, "Indexes");
    if schema.managed_indexes.is_empty() {
        ui.label(RichText::new("none declared").size(11.5).color(MUTED));
    }
    for index in &schema.managed_indexes {
        let text = format!("● {}", index.name);
        if ui.selectable_label(index.entity == focus, RichText::new(text).size(11.).color(MUTED)).clicked() {
            intents.push(Intent::SchemaFocus(index.entity.clone()));
            intents.push(Intent::SchemaSubTab(SchemaSubTab::RulesAndIndexes));
        }
    }
}
