//! Records and columns by the names their schema declares.
use worth_query_installation::facade::ApplicationFieldBindingOwnerKind;
use worth_relational::facade::identity::{KindId, RelationId};
use worth_relational::facade::transactions::planned_single_field_locator;

use super::conflict::{WorthQueryMergedColumn, WorthQueryMergedEntity};
use super::disclosure::Projection;
use super::policies::FieldRef;
use super::records::{EntityState, RelationState};
use super::{
    change::WorthQuerySemanticChange, explained::WorthQueryMergeDecision, secret_projection,
};
use crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout;
use worth_foundational::facade::AspectValue;

pub(super) fn entity(
    layout: &WorthQueryPrimaryGraphLayout,
    shown: &Projection,
    state: &EntityState,
) -> WorthQueryMergedEntity {
    let key = layout
        .unique_columns(state.kind)
        .filter_map(|(locator, _)| FieldRef::of(locator))
        .find_map(|field| state.fields.get(&field).cloned());
    WorthQueryMergedEntity {
        kind: layout.entity_name(state.kind).map(str::to_owned),
        key,
        identity: shown.is_whole().then_some(state.id),
    }
}

pub(super) fn column(
    layout: &WorthQueryPrimaryGraphLayout,
    field: &FieldRef,
) -> WorthQueryMergedColumn {
    WorthQueryMergedColumn {
        locator: planned_single_field_locator(field.aspect.clone(), field.field.clone()),
        aspect: field.aspect.as_str().to_owned(),
        aspect_path: layout
            .declared_aspect_path(field.aspect.as_str())
            .map(str::to_owned),
        field: field.field.as_str().to_owned(),
    }
}

pub(super) fn field_change(
    layout: &WorthQueryPrimaryGraphLayout,
    kind: KindId,
    entity: WorthQueryMergedEntity,
    field: &FieldRef,
    (before, after): (Option<&AspectValue>, Option<&AspectValue>),
    decision: Option<WorthQueryMergeDecision>,
) -> WorthQuerySemanticChange {
    let column = column(layout, field);
    if secret_projection::is_secret(layout, kind, field) {
        WorthQuerySemanticChange::SecretField {
            entity,
            column,
            before: before.and_then(secret_projection::summary),
            after: after.and_then(secret_projection::summary),
            decision,
        }
    } else {
        WorthQuerySemanticChange::Field {
            entity,
            column,
            before: before.cloned(),
            after: after.cloned(),
            decision,
        }
    }
}

pub(super) fn relation_name(layout: &WorthQueryPrimaryGraphLayout, kind: KindId) -> String {
    let found = layout.record_name_admitted(
        ApplicationFieldBindingOwnerKind::Relation,
        kind,
        &mut |_| Ok::<_, std::convert::Infallible>(()),
    );
    match found {
        Ok(name) => name.unwrap_or_default().to_owned(),
        Err(never) => match never {},
    }
}

/// One relation and the records it joins.
pub(super) struct NamedRelation {
    pub(super) identity: Option<RelationId>,
    pub(super) relation: String,
    pub(super) from: WorthQueryMergedEntity,
    pub(super) to: WorthQueryMergedEntity,
}

/// `ends` are the endpoints' states, where either head still holds them.
pub(super) fn relation(
    layout: &WorthQueryPrimaryGraphLayout,
    shown: &Projection,
    state: &RelationState,
    ends: (Option<EntityState>, Option<EntityState>),
) -> NamedRelation {
    let end = |held: Option<EntityState>, identity| match held {
        Some(held) => entity(layout, shown, &held),
        None => WorthQueryMergedEntity {
            kind: None,
            key: None,
            identity: shown.is_whole().then_some(identity),
        },
    };
    NamedRelation {
        identity: shown.is_whole().then_some(state.id),
        relation: relation_name(layout, state.kind),
        from: end(ends.0, state.from),
        to: end(ends.1, state.to),
    }
}
