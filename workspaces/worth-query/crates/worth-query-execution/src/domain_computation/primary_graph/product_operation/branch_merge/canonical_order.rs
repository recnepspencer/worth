//! An order of changes and conflicts that says nothing of the records behind
//! them.
//!
//! Records are read in the order of their identities, and identities are issued
//! in the order records were born. A caller shown only part of the product could
//! learn from that order of births it is not shown.
use worth_foundational::facade::AspectValue;
use worth_relational::facade::transactions::canonical_aspect_value_bytes;

use super::change::{WorthQueryRecordChange, WorthQuerySemanticChange as Change};
use super::conflict::{
    WorthQueryConflictSubject as Subject, WorthQueryMergeConflict, WorthQueryMergedColumn,
    WorthQueryMergedEntity,
};

use super::explained::{
    WorthQueryConflictValues as Values, WorthQueryCounterTerm, WorthQueryMemberDecision,
    WorthQueryMergeDecision, WorthQueryRecordValues,
};
use super::secret_projection::comparison_bytes as secret;
use worth_merge_algebra::Sign;

/// Two items of one place say the same thing, so which comes first says nothing.
type Place = Vec<Vec<u8>>;

pub(super) fn sort(changes: &mut [Change], conflicts: &mut [WorthQueryMergeConflict]) {
    changes.sort_by_cached_key(change);
    conflicts.sort_by_cached_key(conflict);
}

fn change(change: &Change) -> Place {
    let lifecycle = |change: &WorthQueryRecordChange| {
        vec![match change {
            WorthQueryRecordChange::Added => 0,
            WorthQueryRecordChange::Removed => 1,
            WorthQueryRecordChange::Moved => 2,
        }]
    };
    match change {
        Change::Entity {
            entity: named,
            change,
            values,
        } => [
            vec![vec![0]],
            entity(named),
            vec![lifecycle(change)],
            record(values),
        ]
        .concat(),
        Change::Field {
            entity: named,
            column: field,
            before,
            after,
            decision,
        } => [
            vec![vec![1]],
            entity(named),
            column(field),
            vec![value(before.as_ref()), value(after.as_ref())],
            decision.as_ref().map(decided).unwrap_or_default(),
        ]
        .concat(),
        Change::SecretField {
            entity: named,
            column: field,
            before,
            after,
            decision,
        } => [
            vec![vec![6]],
            entity(named),
            column(field),
            vec![secret(before.as_ref()), secret(after.as_ref())],
            decision.as_ref().map(decided).unwrap_or_default(),
        ]
        .concat(),
        Change::Relation {
            relation,
            from,
            to,
            change,
            decision,
        } => [
            vec![vec![2], text(relation)],
            entity(from),
            entity(to),
            vec![lifecycle(change)],
            decision.as_ref().map(member).unwrap_or_default(),
        ]
        .concat(),
        Change::RelationField {
            kind,
            from,
            to,
            column: field,
            before,
            after,
            decision,
            ..
        } => [
            vec![vec![5], text(kind)],
            entity(from),
            entity(to),
            column(field),
            vec![value(before.as_ref()), value(after.as_ref())],
            decision.as_ref().map(decided).unwrap_or_default(),
        ]
        .concat(),
        Change::Naming { name, .. } => vec![vec![4], name.digest().to_vec()],
        Change::Workflow {
            workflow,
            subject,
            change,
        } => [
            vec![vec![3], text(workflow)],
            subject.as_ref().map(entity).unwrap_or_default(),
            vec![vec![*change as u8]],
        ]
        .concat(),
    }
}

fn conflict(conflict: &WorthQueryMergeConflict) -> Place {
    let subject = match conflict.subject() {
        Subject::EntityLifecycle { entity: named } => [vec![vec![0]], entity(named)].concat(),
        Subject::Field {
            entity: named,
            column: field,
        } => [vec![vec![1]], entity(named), column(field)].concat(),
        Subject::Relation { kind, from, to, .. } => {
            [vec![vec![2], text(kind)], entity(from), entity(to)].concat()
        }
        Subject::RelationField {
            kind,
            from,
            to,
            column: field,
            ..
        } => [
            vec![vec![8], text(kind)],
            entity(from),
            entity(to),
            column(field),
        ]
        .concat(),
        Subject::Invariant { .. } => vec![vec![3]],
        Subject::Workflow { workflow, subject } => [
            vec![vec![6], text(workflow)],
            subject.as_ref().map(entity).unwrap_or_default(),
        ]
        .concat(),
        Subject::WorkflowEvidence {
            workflow,
            subject,
            read,
            column: field,
        } => [
            vec![vec![7], text(workflow)],
            subject.as_ref().map(entity).unwrap_or_default(),
            entity(read),
            field.as_ref().map(column).unwrap_or_default(),
        ]
        .concat(),
        Subject::Naming { name } => vec![vec![4], name.digest().to_vec()],
        Subject::Capability { ability } => vec![vec![5], text(ability)],
    };
    let kind = vec![vec![
        conflict.kind() as u8,
        u8::from(conflict.bases_disagree()),
    ]];
    let values = match conflict.values() {
        None => Place::new(),
        Some(Values::Field(decision)) => decided(decision),
        Some(Values::Member(decision)) => member(decision),
        Some(Values::WorkflowEvidence(evidence)) => {
            if let Some(summary) = &evidence.secret {
                let mut place = vec![vec![evidence.cause as u8, evidence.held_on as u8]];
                place.extend(secret_sides(summary));
                return [subject, kind, place].concat();
            }
            let bases = evidence.bases.iter().map(|base| value(base.as_ref()));
            let sides = [
                vec![evidence.cause as u8, evidence.held_on as u8],
                value(evidence.target.as_ref()),
                value(evidence.source.as_ref()),
            ];
            sides.into_iter().chain(bases).collect()
        }
        Some(Values::WorkflowDiverged(cause)) => vec![vec![*cause as u8]],
        Some(Values::Record {
            bases,
            target,
            source,
        }) => [
            bases.iter().flatten().flat_map(record).collect(),
            target.as_ref().map(record).unwrap_or_default(),
            source.as_ref().map(record).unwrap_or_default(),
        ]
        .concat(),
    };
    [subject, kind, values].concat()
}

fn record(values: &WorthQueryRecordValues) -> Place {
    let place = |(named, held)| [column(named), vec![value(Some(held))]].concat();
    let secrets = values
        .secrets()
        .iter()
        .flat_map(|(named, held)| [column(named), vec![secret(held.as_ref())]].concat());
    values.iter().flat_map(place).chain(secrets).collect()
}

fn decided(decision: &WorthQueryMergeDecision) -> Place {
    if let Some(summary) = decision.secret() {
        return secret_sides(summary);
    }
    let sides = [value(decision.target()), value(decision.source())];
    let bases = decision.bases().iter().map(|base| value(base.as_ref()));
    let terms = decision.counter().into_iter().flat_map(|counter| {
        let place = |term: &WorthQueryCounterTerm| {
            let mut place = term.weight.magnitude.to_le_bytes().to_vec();
            place.extend([
                u8::from(term.weight.sign == Sign::Negative),
                u8::from(term.shared),
            ]);
            place
        };
        counter.target.iter().chain(&counter.source).map(place)
    });
    sides.into_iter().chain(bases).chain(terms).collect()
}

fn secret_sides(summary: &super::explained::WorthQuerySecretSides) -> Place {
    [
        secret(summary.target.as_ref()),
        secret(summary.source.as_ref()),
    ]
    .into_iter()
    .chain(summary.bases.iter().map(|base| secret(base.as_ref())))
    .collect()
}

fn member(decision: &WorthQueryMemberDecision) -> Place {
    let held = [decision.base, decision.target, decision.source];
    vec![held.map(u8::from).to_vec()]
}

fn entity(entity: &WorthQueryMergedEntity) -> Place {
    let kind = entity.kind().map(text).unwrap_or_default();
    vec![kind, value(entity.key())]
}

fn column(column: &WorthQueryMergedColumn) -> Place {
    vec![text(column.aspect()), text(column.field())]
}

fn value(value: Option<&AspectValue>) -> Vec<u8> {
    value.map(canonical_aspect_value_bytes).unwrap_or_default()
}

fn text(text: &str) -> Vec<u8> {
    text.as_bytes().to_vec()
}
