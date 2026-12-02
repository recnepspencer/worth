//! Operation Impact sub-tab: every declared operation that reads, writes,
//! creates, deletes, links or unlinks the focused entity or relation.
use spenstar_ui::egui::{RichText, Ui};
use spenstar_ui::feedback::Tone;

use worth_query_host::facade::diagnostics::{OperationContractSummary, SchemaCatalog};

use super::super::chrome::MUTED;
use super::super::widgets::{card, muted, outline, solid};

/// Number of declared operations touching `focus`.
pub(super) fn count(schema: &SchemaCatalog, focus: &str) -> usize {
    let edges = incident_edges(schema, focus);
    schema.operations.iter().filter(|op| !touches(op, focus, &edges).is_empty()).count()
}

pub(super) fn draw(ui: &mut Ui, schema: &SchemaCatalog, focus: &str) {
    let edges = incident_edges(schema, focus);
    let mut shown = 0;
    for op in &schema.operations {
        let badges = touches(op, focus, &edges);
        if !badges.is_empty() {
            operation_card(ui, op, &badges);
            shown += 1;
        }
    }
    if shown == 0 {
        muted(ui, format!("No declared operation touches {focus}."));
    }
}

fn incident_edges<'a>(schema: &'a SchemaCatalog, focus: &str) -> Vec<&'a str> {
    schema
        .relations
        .iter()
        .filter(|r| r.from_entity == focus || r.to_entity == focus)
        .map(|r| r.name.as_str())
        .collect()
}

/// How one operation touches the focus, as badge labels with their tone.
fn touches(op: &OperationContractSummary, focus: &str, edges: &[&str]) -> Vec<(&'static str, Tone)> {
    let field_of = |field: &String| field.split('.').next() == Some(focus);
    let names = |list: &[String]| list.iter().any(|name| name == focus);
    let edge = |list: &[String]| list.iter().any(|name| edges.contains(&name.as_str()));
    let mut out = Vec::new();
    if names(&op.read_entities) || names(&op.read_relations) || op.read_fields.iter().any(field_of) {
        out.push(("READ", Tone::Neutral));
    }
    if op.write_fields.iter().any(field_of) {
        out.push(("WRITE", Tone::Accent));
    }
    if names(&op.creates_entities) {
        out.push(("CREATE", Tone::Success));
    }
    if names(&op.deletes_entities) {
        out.push(("DELETE", Tone::Danger));
    }
    if names(&op.links_relations) || edge(&op.links_relations) {
        out.push(("LINK", Tone::Accent));
    }
    if names(&op.unlinks_relations) || edge(&op.unlinks_relations) {
        out.push(("UNLINK", Tone::Warning));
    }
    out
}

fn operation_card(ui: &mut Ui, op: &OperationContractSummary, badges: &[(&'static str, Tone)]) {
    card(ui, false, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(&op.identity).monospace().size(11.5).strong());
            for (label, tone) in badges {
                solid(ui, label, *tone);
            }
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
        let abilities: Vec<String> =
            op.required_abilities.iter().map(|(ability, scope)| format!("{ability} on {scope}")).collect();
        if !abilities.is_empty() {
            ui.label(RichText::new(format!("requires {}", abilities.join(", "))).size(11.).color(MUTED));
        }
        if !op.emits_effects.is_empty() {
            ui.label(RichText::new(format!("emits {}", op.emits_effects.join(", "))).size(11.).color(MUTED));
        }
    });
}
