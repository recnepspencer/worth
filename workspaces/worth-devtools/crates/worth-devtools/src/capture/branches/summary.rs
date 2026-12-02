//! Folds a public `MergePreview` into per-entity field cards, edge rows,
//! MonotonicCounter sums and conflict cards.
use std::collections::BTreeMap;

use worth_query_host::facade::branches::{
    AppliedPolicy, AspectValue, BranchEntry, CounterTerm, MergeDecision, MergePreview,
    MergedEntity, RecordChange, SemanticChange,
};

use super::dto::*;
use super::values::{conflict_card, entity_label, fmt_value, policy_badge, value_as_i64};

pub fn branch_info(entry: &BranchEntry) -> BranchInfo {
    BranchInfo {
        name: entry.name().to_owned(),
        revision: entry.revision().get(),
        commit_generation: entry.commit_generation(),
        serving: entry.is_serving(),
    }
}

pub fn summarize_preview(
    target_name: &str,
    target: &BranchEntry,
    source_name: &str,
    source: &BranchEntry,
    preview: &MergePreview,
) -> MergePreviewView {
    let (entities, edges) = fold_changes(preview.changes());
    let conflicts = preview
        .conflicts()
        .iter()
        .enumerate()
        .map(|(i, c)| conflict_card(i, c))
        .collect();
    MergePreviewView {
        target: target_name.to_owned(),
        target_rev: target.revision().get(),
        source: source_name.to_owned(),
        source_rev: source.revision().get(),
        already_current: false,
        entities,
        edges,
        conflicts,
        review_token: preview.review().cloned(),
    }
}

/// Semantic changes folded into one card per record, in record order, and
/// the relation rows beside them.
pub fn fold_changes(changes: &[SemanticChange]) -> (Vec<EntityDiffCard>, Vec<EdgeDiffRow>) {
    let mut cards: BTreeMap<(String, String), EntityDiffCard> = BTreeMap::new();
    let mut edges = Vec::new();
    for change in changes {
        apply_change(&mut cards, &mut edges, change);
    }
    (cards.into_values().collect(), edges)
}

fn apply_change(
    cards: &mut BTreeMap<(String, String), EntityDiffCard>,
    edges: &mut Vec<EdgeDiffRow>,
    change: &SemanticChange,
) {
    match change {
        SemanticChange::Entity { entity, change, values } => {
            let card = card_for(cards, entity, record_change_label(*change));
            let removed = matches!(change, RecordChange::Removed);
            card.fields.extend(values.iter().map(|(col, val)| record_row(col.field(), val, removed)));
        }
        SemanticChange::Field { entity, column, before, after, decision } => {
            let card = card_for(cards, entity, "Modified");
            let row = field_row(column.field(), before.as_ref(), after.as_ref(), decision.as_ref());
            card.fields.push(row);
        }
        SemanticChange::Relation { relation, from, to, change, decision } => {
            edges.push(edge_row(relation, from, to, *change, decision.as_ref().map(|d| d.policy)));
        }
        _ => {}
    }
}

fn edge_row(
    relation: &str,
    from: &MergedEntity,
    to: &MergedEntity,
    change: RecordChange,
    policy: Option<AppliedPolicy>,
) -> EdgeDiffRow {
    let (from_kind, from) = entity_label(from);
    let (change_label, sign) = match change {
        RecordChange::Added => ("+ Added", LineSign::Added),
        RecordChange::Removed => ("- Removed", LineSign::Removed),
        RecordChange::Moved => ("~ Moved", LineSign::Added),
    };
    EdgeDiffRow {
        relation: relation.to_owned(),
        from_kind,
        from,
        to: entity_label(to).1,
        change_label: change_label.to_owned(),
        sign,
        policy: policy.map(policy_badge),
    }
}

fn card_for<'a>(
    cards: &'a mut BTreeMap<(String, String), EntityDiffCard>,
    entity: &MergedEntity,
    label: &str,
) -> &'a mut EntityDiffCard {
    let (kind, key) = entity_label(entity);
    cards
        .entry((kind.clone(), key.clone()))
        .or_insert_with(|| EntityDiffCard {
            kind,
            key,
            change_label: label.to_owned(),
            fields: Vec::new(),
        })
}

fn field_row(
    field: &str,
    before: Option<&AspectValue>,
    after: Option<&AspectValue>,
    decision: Option<&MergeDecision>,
) -> FieldDiffRow {
    let after_str = fmt_value(after);
    match decision {
        Some(dec) => FieldDiffRow {
            field: field.to_owned(),
            policy: policy_badge(dec.policy()),
            base: dec.base().map(|v| fmt_value(Some(v))),
            ours: fmt_value(dec.target()),
            theirs: fmt_value(dec.source()),
            merged: Some(after_str),
            counter_sum: counter_sum(dec, after),
            is_conflict: false,
        },
        None => FieldDiffRow {
            field: field.to_owned(),
            policy: PolicyBadge::FailOnConflict,
            base: None,
            ours: fmt_value(before),
            theirs: after_str.clone(),
            merged: Some(after_str),
            counter_sum: None,
            is_conflict: false,
        },
    }
}

/// A created record's value is theirs and merged; a deleted one's was ours
/// and is gone from both.
fn record_row(field: &str, value: &AspectValue, removed: bool) -> FieldDiffRow {
    let shown = fmt_value(Some(value));
    let (ours, theirs) = if removed { (shown, "—".to_owned()) } else { ("—".to_owned(), shown) };
    FieldDiffRow {
        field: field.to_owned(),
        policy: PolicyBadge::FailOnConflict,
        base: None,
        ours,
        merged: Some(theirs.clone()),
        theirs,
        counter_sum: None,
        is_conflict: false,
    }
}

fn record_change_label(change: RecordChange) -> &'static str {
    match change {
        RecordChange::Added => "Created",
        RecordChange::Removed => "Deleted",
        RecordChange::Moved => "Modified",
    }
}

/// One MonotonicCounter field: its base and merged values, and the target's and
/// source's per-branch deltas since the base (each branch's own counter terms).
fn counter_sum(decision: &MergeDecision, merged: Option<&AspectValue>) -> Option<CounterSumView> {
    let terms = decision.counter()?;
    let sum_terms = |slice: &[CounterTerm], skip_shared: bool| -> Option<i64> {
        let total = slice
            .iter()
            .filter(|t| !(skip_shared && t.shared))
            .map(|t| t.weight.to_i128())
            .try_fold(0_i128, |acc, w| acc.checked_add(w?))?;
        i64::try_from(total).ok()
    };
    Some(CounterSumView {
        base: value_as_i64(decision.base())?,
        ours: sum_terms(&terms.target, false)?,
        theirs: sum_terms(&terms.source, true)?,
        merged: value_as_i64(merged)?,
    })
}
