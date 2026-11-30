//! Records and columns by the names their schema declares.
use worth_query_installation::facade::ApplicationFieldBindingOwnerKind;
use worth_relational::facade::identity::KindId;
use worth_relational::facade::transactions::planned_single_field_locator;

use super::conflict::{WorthQueryMergedColumn, WorthQueryMergedEntity};
use super::policies::FieldRef;
use super::records::{EntityState, RelationState};
use crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout;

pub(super) fn entity(
    layout: &WorthQueryPrimaryGraphLayout,
    state: &EntityState,
) -> WorthQueryMergedEntity {
    let key = layout
        .unique_columns(state.kind)
        .filter_map(|(locator, _)| FieldRef::of(locator))
        .find_map(|field| state.fields.get(&field).cloned());
    WorthQueryMergedEntity {
        kind: layout
            .entity_name(state.kind)
            .unwrap_or_default()
            .to_owned(),
        key,
        identity: state.id,
    }
}

pub(super) fn column(field: &FieldRef) -> WorthQueryMergedColumn {
    WorthQueryMergedColumn {
        locator: planned_single_field_locator(field.aspect.clone(), field.field.clone()),
        aspect: field.aspect.as_str().to_owned(),
        field: field.field.as_str().to_owned(),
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
    pub(super) relation: String,
    pub(super) from: WorthQueryMergedEntity,
    pub(super) to: WorthQueryMergedEntity,
}

/// `ends` are the endpoints' states, where either head still holds them.
pub(super) fn relation(
    layout: &WorthQueryPrimaryGraphLayout,
    state: &RelationState,
    ends: (Option<EntityState>, Option<EntityState>),
) -> NamedRelation {
    let end = |held: Option<EntityState>, identity| match held {
        Some(held) => entity(layout, &held),
        None => WorthQueryMergedEntity {
            kind: String::new(),
            key: None,
            identity,
        },
    };
    NamedRelation {
        relation: relation_name(layout, state.kind),
        from: end(ends.0, state.from),
        to: end(ends.1, state.to),
    }
}
