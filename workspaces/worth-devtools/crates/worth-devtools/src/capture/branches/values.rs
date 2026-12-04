//! Display text for Semantic Git values, policies, conflicts and denials.
use worth_query_host::facade::{
    branches::{
        AppliedPolicy, AspectValue, BranchDenial, ConflictKind, ConflictSubject, ConflictValues,
        MergeDenial, MergePreviewConflict, MergedEntity, ViolatedRule,
    },
    Reportable,
};

use super::dto::{ConflictCard, PolicyBadge};

pub fn conflict_card(index: usize, c: &MergePreviewConflict) -> ConflictCard {
    let (base, ours, theirs) = match c.values() {
        Some(ConflictValues::Field(vals)) => (
            vals.base().map(|v| fmt_value(Some(v))),
            Some(fmt_value(vals.target())),
            Some(fmt_value(vals.source())),
        ),
        _ => (None, None, None),
    };
    let (entity, field) = match c.subject() {
        ConflictSubject::Field { entity, column } => {
            (Some(entity_label(entity)), Some(column.field().to_owned()))
        }
        ConflictSubject::EntityLifecycle { entity } => (Some(entity_label(entity)), None),
        _ => (None, None),
    };
    ConflictCard {
        index,
        kind: conflict_kind_label(c.kind()).to_owned(),
        subject: conflict_subject_label(c.subject()),
        entity,
        field,
        detail: conflict_detail(c),
        base,
        ours,
        theirs,
        is_field_resolvable: matches!(c.subject(), ConflictSubject::Field { .. }),
    }
}

/// `(kind, key)` of a merged record: `("Task", "TASK-103")`.
pub fn entity_label(entity: &MergedEntity) -> (String, String) {
    let kind = entity.kind().unwrap_or("Record").to_owned();
    let key = entity
        .key()
        .map(|k| fmt_value(Some(k)))
        .unwrap_or_else(|| entity.to_string());
    (kind, key)
}

pub fn conflict_kind_label(kind: ConflictKind) -> &'static str {
    kind.code()
}

pub fn conflict_detail(c: &MergePreviewConflict) -> String {
    format!("{} ({})", c.kind(), conflict_subject_label(c.subject()))
}

fn conflict_subject_label(subject: &ConflictSubject) -> String {
    match subject {
        ConflictSubject::Field { entity, column } => format!("{entity} · {column}"),
        ConflictSubject::EntityLifecycle { entity } => entity.to_string(),
        ConflictSubject::Relation { kind, from, to, .. } => format!("{from} —{kind}→ {to}"),
        ConflictSubject::RelationField {
            kind,
            from,
            to,
            column,
            ..
        } => {
            format!("{from} —{kind}.{column}→ {to}")
        }
        ConflictSubject::Invariant {
            rule: ViolatedRule::Declared(r),
        } => format!("Invariant {r:?}"),
        ConflictSubject::Invariant {
            rule: ViolatedRule::AcyclicityViolation,
        } => "Acyclicity".to_owned(),
        ConflictSubject::Invariant {
            rule: ViolatedRule::Schema,
        } => "Installed Schema Law (e.g. Acyclicity)".into(),
        ConflictSubject::Workflow { workflow, .. } => format!("Workflow {workflow}"),
        ConflictSubject::WorkflowEvidence { workflow, .. } => {
            format!("Workflow evidence {workflow}")
        }
        ConflictSubject::Naming { name } => format!("Name {name:?}"),
        ConflictSubject::Capability { ability } => format!("Capability {ability}"),
    }
}

pub fn policy_badge(policy: AppliedPolicy) -> PolicyBadge {
    match policy {
        AppliedPolicy::FailOnConflict => PolicyBadge::FailOnConflict,
        AppliedPolicy::MonotonicCounter => PolicyBadge::MonotonicCounter,
        AppliedPolicy::UnionOnlySet | AppliedPolicy::TombstonedSet(_) => PolicyBadge::AdditiveSet,
        AppliedPolicy::Custom(_) => PolicyBadge::Custom,
    }
}

pub fn value_as_i64(v: Option<&AspectValue>) -> Option<i64> {
    match v? {
        AspectValue::Int64(n) => Some(*n),
        AspectValue::UInt64(n) => i64::try_from(*n).ok(),
        _ => None,
    }
}

pub fn fmt_value(v: Option<&AspectValue>) -> String {
    match v {
        None | Some(AspectValue::Null) => "—".into(),
        Some(AspectValue::Bool(b)) => b.to_string(),
        Some(AspectValue::Int64(n)) => n.to_string(),
        Some(AspectValue::UInt64(n)) => n.to_string(),
        Some(AspectValue::String(s)) => s.canonical_text().into_owned(),
        Some(AspectValue::Date(d)) => d.to_string(),
        Some(AspectValue::Timestamp(t)) => t.to_rfc3339().unwrap_or_else(|_| format!("{t:?}")),
        Some(other) => format!("{other:?}"),
    }
}

pub fn hex_digest(bytes: &[u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub fn format_denial(denial: BranchDenial) -> String {
    let code = denial.report_code();
    let msg = match &denial {
        BranchDenial::AbilityDenied(ability) => {
            format!("ReBAC denied: current principal does not hold {ability:?}.")
        }
        BranchDenial::BranchAlreadyExists => "A branch with that name already exists.".into(),
        BranchDenial::NotFound => "Branch not found.".into(),
        BranchDenial::Moved | BranchDenial::SourceMoved => {
            "Branch head moved since preview. Refresh preview before merging.".into()
        }
        BranchDenial::Merge(MergeDenial::Protected(_)) => "Target branch is protected.".into(),
        BranchDenial::Merge(other) => format!("Merge refused: {other:?}"),
        other => format!("{other:?}"),
    };
    format!("[{code}] {msg}")
}
