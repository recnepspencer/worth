use worth_foundational::facade::{AspectKey, CanonicalFieldPath};
use worth_relational::facade::{
    identity::{EntityId, KindId, LineageId, RelationId},
    indexes::DerivedIndexId,
    storage::AuthoritativeFieldComparisonKey,
};

use crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationAdjacencyDirection;

/// Exact reverse-posting selectors. These are derived addresses, not facts or
/// revision evidence; a match identifies the retained fact to verify.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum FactPostingKey {
    // Registration reads this leading range to check only selection postings.
    CurrentOutputSource(super::super::SemanticSource),
    SourcePublication(
        std::sync::Arc<
            crate::domain_computation::primary_graph::application_contribution::OutputSourceAddress,
        >,
    ),
    EntityLifecycle(EntityId),
    RelationLifecycle(RelationId),
    AspectRevision {
        entity: EntityId,
        aspect: AspectKey,
    },
    FieldRevision {
        entity: EntityId,
        aspect: AspectKey,
        path: CanonicalFieldPath,
    },
    RelationFieldRevision {
        relation: RelationId,
        aspect: AspectKey,
        path: CanonicalFieldPath,
    },
    RelationMembership {
        kind: KindId,
        from: EntityId,
        to: EntityId,
    },
    Adjacency {
        kind: KindId,
        anchor: EntityId,
        direction: WorthQueryApplicationAdjacencyDirection,
    },
    IndexMembership {
        index: DerivedIndexId,
        kind: KindId,
        aspect: AspectKey,
        path: CanonicalFieldPath,
        key: AuthoritativeFieldComparisonKey,
    },
    AggregateTarget(DerivedIndexId, EntityId),
    IndexDefinition(DerivedIndexId),
    /// A committed lineage event ended, split, merged away, replaced or
    /// restored from this lineage.
    PersistentNameLineage(LineageId),
    /// A committed lineage event birthed the name with this digest.
    PersistentNameBirth([u8; 32]),
}
