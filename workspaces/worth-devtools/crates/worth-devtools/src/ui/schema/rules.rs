//! Invariants & Indexes sub-tab: managed indexes attached to the focused entity,
//! graph laws on a focused relation, and program-wide invariants.
use spenstar_ui::egui::{RichText, Ui};
use spenstar_ui::feedback::Tone;

use worth_query_host::facade::diagnostics::SchemaCatalog;

use super::inspector::law_text;
use super::super::chrome::ACCENT;
use super::super::widgets::{card, muted, solid, table, yes};

pub(super) fn count(schema: &SchemaCatalog, focus: &str) -> usize {
    let indexes = schema.managed_indexes.iter().filter(|idx| idx.entity == focus).count();
    let laws = schema
        .relations
        .iter()
        .find(|r| r.name == focus)
        .map_or(0, |r| r.graph_laws.len());
    indexes + laws + schema.invariants.len()
}

pub(super) fn draw(ui: &mut Ui, schema: &SchemaCatalog, focus: &str) {
    let indexes: Vec<_> = schema.managed_indexes.iter().filter(|i| i.entity == focus).collect();
    card(ui, false, |ui| {
        ui.label(RichText::new(format!("Managed Indexes on {focus}")).size(11.5).strong().color(ACCENT));
        if indexes.is_empty() {
            muted(ui, format!("No managed indexes declared on {focus}."));
        } else {
            let rows: Vec<Vec<String>> = indexes
                .iter()
                .map(|i| {
                    vec![
                        i.name.clone(),
                        format!("{} v{}", i.provider, i.provider_version),
                        i.structure.clone(),
                        format!("{} ({})", i.probe_type, i.probe_scalar_family),
                        i.maintenance.clone(),
                        yes(i.has_refinement),
                    ]
                })
                .collect();
            table(ui, "schema_idx", &["index", "provider", "structure", "probe", "maintenance", "refined"], &rows);
        }
    });
    if let Some(rel) = schema.relations.iter().find(|r| r.name == focus) {
        card(ui, false, |ui| {
            ui.label(RichText::new(format!("Graph Laws on {}", rel.name)).size(11.5).strong().color(ACCENT));
            if rel.graph_laws.is_empty() {
                muted(ui, "No graph laws declared.");
            } else {
                ui.horizontal_wrapped(|ui| {
                    for law in &rel.graph_laws {
                        solid(ui, &law_text(law), Tone::Accent);
                    }
                });
            }
        });
    }
    invariants_card(ui, schema);
}

fn invariants_card(ui: &mut Ui, schema: &SchemaCatalog) {
    card(ui, false, |ui| {
        ui.label(RichText::new("Program Invariants").size(11.5).strong().color(ACCENT));
        if schema.invariants.is_empty() {
            return muted(ui, "No program invariants declared.");
        }
        let rows: Vec<Vec<String>> = schema
            .invariants
            .iter()
            .map(|inv| {
                vec![
                    format!("{} v{}.{}", inv.name, inv.major, inv.minor),
                    inv.execution_point.clone(),
                    inv.enforcement.clone(),
                    inv.provider.clone(),
                    inv.cost_posture.clone(),
                ]
            })
            .collect();
        table(ui, "schema_inv", &["invariant", "when", "enforcement", "provider", "cost"], &rows);
    });
}
