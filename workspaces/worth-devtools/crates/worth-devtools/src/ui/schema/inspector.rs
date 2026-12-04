//! The `Fields` sub-tab of the Schema inspector: tidy aspect badges with full
//! ID on hover, entity fields with merge-policy chips, or relation laws & payload.
use spenstar_ui::egui::{RichText, Ui};
use spenstar_ui::feedback::Tone;

use worth_query_host::facade::diagnostics::{
    EntityDescriptor, FieldDescriptor, FieldMergePolicySummary, GraphLawSummary,
    RelationDeletionPolicySummary, RelationDescriptor, RelationMergePolicySummary, SchemaCatalog,
};

use super::super::chips::chip;
use super::super::chrome::{BORDER, MUTED, SURFACE};
use super::super::format::short_prefix;
use super::super::widgets::{badge, card, field_label, kv, muted, solid, table, yes};

pub(super) fn field_count(schema: &SchemaCatalog, focus: &str) -> usize {
    if let Some(entity) = schema.entities.iter().find(|e| e.name == focus) {
        entity.fields.len()
    } else if let Some(relation) = schema.relations.iter().find(|r| r.name == focus) {
        relation.payload_fields.len()
    } else {
        0
    }
}

pub(super) fn draw(ui: &mut Ui, schema: &SchemaCatalog, focus: &str) {
    if let Some(entity) = schema.entities.iter().find(|e| e.name == focus) {
        entity_card(ui, entity);
    } else if let Some(relation) = schema.relations.iter().find(|r| r.name == focus) {
        relation_card(ui, relation);
    } else {
        muted(ui, "Pick an entity or relation.");
    }
}

fn entity_card(ui: &mut Ui, entity: &EntityDescriptor) {
    card(ui, false, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("Entity {}", entity.name)).size(12.).strong());
            for aspect in &entity.aspects {
                let short = short_prefix(&aspect.aspect_id, 8);
                let label = format!("Aspect {short} · {}", aspect.absence_law);
                let hover = format!(
                    "Aspect {} (id {}, rev {}) · {}",
                    aspect.aspect_id, aspect.identity, aspect.revision, aspect.absence_law
                );
                chip(ui, &label, SURFACE, BORDER, MUTED).on_hover_text(hover);
            }
        });
        ui.add_space(4.);
        fields(ui, &format!("schema_fields_{}", entity.name), &entity.fields);
    });
}

fn fields(ui: &mut Ui, id: &str, fields: &[FieldDescriptor]) {
    let rows: Vec<Vec<String>> = fields
        .iter()
        .map(|f| {
            vec![
                field_label(&f.aspect, &f.name, fields.iter().map(|g| g.name.as_str())),
                f.value_type.clone(),
                policy_text(f.merge_policy),
                yes(f.writable),
                yes(f.equality_queryable),
                yes(f.unique),
            ]
        })
        .collect();
    table(ui, id, &["field", "type", "merge policy", "writable", "eq-query", "unique"], &rows);
    let custom: Vec<_> =
        fields.iter().filter(|f| f.merge_policy != FieldMergePolicySummary::FailOnConflict).collect();
    if !custom.is_empty() {
        ui.add_space(4.);
        ui.horizontal_wrapped(|ui| {
            for field in custom {
                badge(ui, &format!("{} · {}", field.name, policy_text(field.merge_policy)), Tone::Accent);
            }
        });
    }
}

fn relation_card(ui: &mut Ui, relation: &RelationDescriptor) {
    card(ui, false, |ui| {
        ui.label(RichText::new(format!("Relation {}", relation.name)).size(12.).strong());
        kv(ui, "Edge", &format!("{} → {}", relation.from_entity, relation.to_entity));
        ui.horizontal_wrapped(|ui| {
            for law in &relation.graph_laws {
                solid(ui, &law_text(law), Tone::Accent);
            }
            if relation.deletion == RelationDeletionPolicySummary::RejectDeleteWithLiveRelations {
                solid(ui, "RESTRICT", Tone::Warning);
            }
            badge(ui, &relation_policy_text(relation.merge_policy), Tone::Neutral);
        });
        kv(ui, "On endpoint delete", &format!("{:?}", relation.deletion));
        if !relation.payload_fields.is_empty() {
            fields(ui, &format!("schema_payload_{}", relation.name), &relation.payload_fields);
        }
    });
}

pub(super) fn law_text(law: &GraphLawSummary) -> String {
    match law {
        GraphLawSummary::Acyclic => "ACYCLIC".into(),
        GraphLawSummary::NoSelfEdges => "NO-SELF".into(),
        GraphLawSummary::Unique(_) => "UNIQUE".into(),
        GraphLawSummary::Symmetric => "SYMMETRIC".into(),
        GraphLawSummary::SamePartition => "SAME-PARTITION".into(),
        GraphLawSummary::Orbit => "ORBIT".into(),
        GraphLawSummary::OwnedParentChild { child, .. } => format!("OWNS {child}"),
        GraphLawSummary::Cardinality { .. } => "CARDINALITY".into(),
        GraphLawSummary::ReachabilityClosure { index, max_depth, .. } => {
            format!("CLOSURE {index} ≤{max_depth}")
        }
        GraphLawSummary::CrossContext(rule) => format!("CROSS-CONTEXT {rule:?}"),
        GraphLawSummary::MinReachability { minimum_reachable_targets, .. } => {
            format!("REACHES >={minimum_reachable_targets}")
        }
    }
}

fn policy_text(policy: FieldMergePolicySummary) -> String {
    match policy {
        FieldMergePolicySummary::FailOnConflict => "FailOnConflict".into(),
        FieldMergePolicySummary::MonotonicCounter => "MonotonicCounter".into(),
        FieldMergePolicySummary::Custom { name, version, .. } => format!("{name} v{version}"),
    }
}

fn relation_policy_text(policy: RelationMergePolicySummary) -> String {
    match policy {
        RelationMergePolicySummary::FailOnConflict => "FailOnConflict".into(),
        RelationMergePolicySummary::UnionOnly => "AdditiveSet".into(),
        RelationMergePolicySummary::TombstonedDelta { concurrent_rule } => {
            format!("TombstonedDelta · {concurrent_rule:?}")
        }
    }
}
