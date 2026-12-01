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
        } => [vec![vec![0]], entity(named), vec![lifecycle(change)]].concat(),
        Change::Field {
            entity: named,
            column: field,
            before,
            after,
        } => [
            vec![vec![1]],
            entity(named),
            column(field),
            vec![value(before.as_ref()), value(after.as_ref())],
        ]
        .concat(),
        Change::Relation {
            relation,
            from,
            to,
            change,
        } => [
            vec![vec![2], text(relation)],
            entity(from),
            entity(to),
            vec![lifecycle(change)],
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
        Subject::Invariant { .. } => vec![vec![3]],
        Subject::Naming { name } => vec![vec![4], text(name)],
        Subject::Capability { ability } => vec![vec![5], text(ability)],
    };
    let kind = vec![vec![
        conflict.kind() as u8,
        u8::from(conflict.bases_disagree()),
    ]];
    [subject, kind].concat()
}

fn entity(entity: &WorthQueryMergedEntity) -> Place {
    vec![text(entity.kind()), value(entity.key())]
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
