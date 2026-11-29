//! The owner-scoped child-key law carried by one composite index definition.
use super::definition::{DerivedIndexDefinition, DerivedIndexId, DerivedIndexKind};
use super::related_entity_ordering::{RelatedEntityEndpoint, RelatedEntityOrderingDirection};
use crate::identity::data::KindId;
use worth_foundational::facade::AspectFieldLocator;

/// One installed `(owner, key) -> child` law and the index that backs it.
/// Children are the relation's sources and the owner is its target.
#[derive(Clone, Copy, Debug)]
pub struct OwnedKeyScope<'a> {
    pub index_id: DerivedIndexId,
    pub relation_kind_id: KindId,
    pub child_kind_id: KindId,
    pub key_locator: &'a AspectFieldLocator,
}

impl<'a> OwnedKeyScope<'a> {
    /// A kind-scoped ordering index on one ascending child field declares that
    /// field unique under each owner. Every other definition declares nothing.
    pub fn of(definition: &'a DerivedIndexDefinition) -> Option<Self> {
        let DerivedIndexKind::RelatedEntityOrdering {
            relation_kind,
            parent_endpoint: RelatedEntityEndpoint::TargetParent,
            child_kind,
            ordering,
        } = &definition.kind
        else {
            return None;
        };
        let [field] = ordering.as_slice() else {
            return None;
        };
        (definition.unique_entity_kind == Some(*child_kind)
            && field.direction() == RelatedEntityOrderingDirection::Ascending)
            .then_some(Self {
                index_id: definition.index_id,
                relation_kind_id: *relation_kind,
                child_kind_id: *child_kind,
                key_locator: field.locator(),
            })
    }
}
