//! Declared Operation Contract card inside the Transaction Inspector Drawer,
//! cross-referenced directly from `SchemaCatalog.operations` by `operation_id`.
use spenstar_ui::egui::{RichText, Ui};
use spenstar_ui::feedback::Tone;

use worth_query_host::facade::diagnostics::{OperationContractSummary, SchemaCatalog};

use super::super::chrome::ACCENT;
use super::super::widgets::{card, kv, muted, outline};

pub(super) fn draw(ui: &mut Ui, schema: &SchemaCatalog, operation_id: &str) {
    let Some(op) = schema.operations.iter().find(|op| op.identity == operation_id) else {
        return card(ui, false, |ui| {
            ui.label(RichText::new("Declared Operation Contract").size(11.5).strong().color(ACCENT));
            muted(ui, format!("Built-in operation ({operation_id}) — no schema action contract."));
        });
    };
    card(ui, false, |ui| {
        header(ui, op);
        footprint(ui, op);
    });
}

fn header(ui: &mut Ui, op: &OperationContractSummary) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Declared Operation Contract").size(11.5).strong().color(ACCENT));
        if op.principal_only {
            outline(ui, "principal-only", Tone::Neutral);
        }
        if let Some(family) = &op.external_effect_family {
            outline(ui, &format!("effect · {family}"), Tone::Warning);
        }
        if op.has_aftermath {
            outline(ui, "aftermath", Tone::Accent);
        }
    });
}

fn footprint(ui: &mut Ui, op: &OperationContractSummary) {
    let abilities: Vec<String> =
        op.required_abilities.iter().map(|(a, s)| format!("{a}({s})")).collect();
    ui.horizontal_wrapped(|ui| {
        kv(ui, "Required", &join_or_dash(&abilities));
        let effect = op.external_effect_family.as_deref().unwrap_or("none");
        let aftermath = if op.has_aftermath { "declared" } else { "none" };
        kv(ui, "Effect / Aftermath", &format!("{effect} / {aftermath}"));
    });
    let reads = join_lists(&[&op.read_entities, &op.read_relations, &short_fields(&op.read_fields)]);
    kv(ui, "Reads", &reads);
    kv(ui, "Writes", &join_or_dash(&short_fields(&op.write_fields)));
    ui.horizontal_wrapped(|ui| {
        kv(ui, "Creates / Deletes", &format_pair("+", &op.creates_entities, "-", &op.deletes_entities));
        kv(ui, "Links / Unlinks", &format_pair("+", &op.links_relations, "-", &op.unlinks_relations));
    });
}

fn short_fields(fields: &[String]) -> Vec<String> {
    fields
        .iter()
        .map(|f| {
            let mut parts = f.split('.');
            match (parts.next(), parts.next(), parts.next()) {
                (Some(owner), Some(_aspect), Some(field)) => format!("{owner}.{field}"),
                _ => f.clone(),
            }
        })
        .collect()
}

fn join_or_dash(items: &[String]) -> String {
    if items.is_empty() { "—".into() } else { items.join(", ") }
}

fn join_lists(lists: &[&[String]]) -> String {
    let all: Vec<&str> = lists.iter().flat_map(|list| list.iter().map(String::as_str)).collect();
    if all.is_empty() { "—".into() } else { all.join(", ") }
}

fn format_pair(pos: &str, added: &[String], neg: &str, removed: &[String]) -> String {
    let mut parts: Vec<String> = added.iter().map(|s| format!("{pos}{s}")).collect();
    parts.extend(removed.iter().map(|s| format!("{neg}{s}")));
    join_or_dash(&parts)
}
