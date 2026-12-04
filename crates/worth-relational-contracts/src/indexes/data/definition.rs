//! Replayable descriptors for installed derived indexes.
use super::related_entity_ordering::{RelatedEntityEndpoint, RelatedEntityOrderingField};
use super::relation_join::RelationJoinDefinition;
use serde::{Deserialize, Serialize};
use worth_foundational::facade::AspectFieldLocator;

/// Identifies a derived-index definition within its owning runtime.
/// The coordinate grants no read, mutation or lifecycle authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DerivedIndexId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DerivedIndexGenerationId(pub u64);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DerivedIndexKind {
    EntityField {
        #[serde(with = "crate::aspect_wire::serde_canonical_aspect_field_locator")]
        field_locator: AspectFieldLocator,
    },
    RelationField {
        #[serde(with = "crate::aspect_wire::serde_canonical_aspect_field_locator")]
        field_locator: AspectFieldLocator,
    },
    RelatedEntityOrdering {
        relation_kind: crate::identity::data::KindId,
        parent_endpoint: RelatedEntityEndpoint,
        child_kind: crate::identity::data::KindId,
        ordering: Vec<RelatedEntityOrderingField>,
    },
    RelationJoin(RelationJoinDefinition),
    IncomingRelationFieldAggregate {
        relation_kind: crate::identity::data::KindId,
        target_kind: crate::identity::data::KindId,
        #[serde(with = "crate::aspect_wire::serde_canonical_aspect_field_locator")]
        source_field: AspectFieldLocator,
        op: super::incoming_relation_aggregate::IncomingRelationAggregateOp,
    },
    /// The maintained closure of one recursive relation: every pair of live
    /// `entity_kind` entities joined by a path of live `relation_kind`
    /// relations, with its shortest distance. A graph with a shortest path
    /// longer than `max_depth`, or a closure larger than `max_pairs`, keeps
    /// the closure over budget (edges only; readers walk the relation live)
    /// rather than refusing the commit.
    RelationReachability {
        relation_kind: crate::identity::data::KindId,
        entity_kind: crate::identity::data::KindId,
        max_depth: u32,
        max_pairs: u64,
    },
    /// The maintained closure of one authorization path's product graph:
    /// whether the path reaches a scope from a principal is one stored pair.
    /// A graph past `max_pairs` keeps it over budget (no pairs; readers walk
    /// the path's steps) rather than refusing the commit.
    AuthorizationPathMaterialization(
        super::path_materialization::AuthorizationPathMaterializationDefinition,
    ),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DerivedIndexDefinition {
    pub index_id: DerivedIndexId,
    pub name: String,
    pub kind: DerivedIndexKind,
    pub branch_scoped: bool,
    /// The entity kind this index keeps unique: by field value on an
    /// `EntityField` index, or by key under one owner on a
    /// `RelatedEntityOrdering` index whose sources are the owned children.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unique_entity_kind: Option<crate::identity::data::KindId>,
}

/// Operations used by the Relational owners.
pub trait DerivedIndexDefinitionOwnerPort: Sized {
    fn owned_retained_bytes(&self) -> u64;
}

impl DerivedIndexDefinitionOwnerPort for DerivedIndexDefinition {
    fn owned_retained_bytes(&self) -> u64 {
        let kind_bytes = match &self.kind {
            DerivedIndexKind::EntityField { field_locator }
            | DerivedIndexKind::RelationField { field_locator } => {
                field_locator.owned_retained_bytes() as u64
            }
            DerivedIndexKind::RelatedEntityOrdering { ordering, .. } => (ordering.capacity()
                as u64)
                .saturating_mul(std::mem::size_of::<RelatedEntityOrderingField>() as u64)
                .saturating_add(
                    ordering
                        .iter()
                        .map(|field| field.locator().owned_retained_bytes() as u64)
                        .sum::<u64>(),
                ),
            DerivedIndexKind::RelationJoin(_) | DerivedIndexKind::RelationReachability { .. } => 0,
            DerivedIndexKind::IncomingRelationFieldAggregate { source_field, .. } => {
                source_field.owned_retained_bytes() as u64
            }
            DerivedIndexKind::AuthorizationPathMaterialization(path) => (path.steps.capacity()
                as u64)
                .saturating_mul(
                    std::mem::size_of::<super::path_materialization::MaterializedPathStep>()
                        as u64,
                ),
        };
        (self.name.capacity() as u64).saturating_add(kind_bytes)
    }
}
