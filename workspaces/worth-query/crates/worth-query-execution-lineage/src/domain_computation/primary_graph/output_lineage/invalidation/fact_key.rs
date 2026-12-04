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
    /// One root's range of a maintained reachability closure.
    ReachabilityRow(
        DerivedIndexId,
        EntityId,
        worth_relational::facade::indexes::ReachabilityDirection,
    ),
    IndexDefinition(DerivedIndexId),
    /// A committed lineage event ended, split, merged away, replaced or
    /// restored from this lineage.
    PersistentNameLineage(LineageId),
    /// A committed lineage event birthed the name with this digest.
    PersistentNameBirth([u8; 32]),
}

impl FactPostingKey {
    pub(in crate::domain_computation::primary_graph) fn owned_retained_bytes(&self) -> usize {
        match self {
            Self::AspectRevision { aspect, .. } => aspect.owned_retained_bytes(),
            Self::FieldRevision { aspect, path, .. }
            | Self::RelationFieldRevision { aspect, path, .. } => aspect
                .owned_retained_bytes()
                .saturating_add(path.owned_retained_bytes()),
            Self::IndexMembership {
                aspect, path, key, ..
            } => aspect
                .owned_retained_bytes()
                .saturating_add(path.owned_retained_bytes())
                .saturating_add(usize::try_from(key.owned_retained_bytes()).unwrap_or(usize::MAX)),
            // The committed reading recorder never captures source publication keys.
            Self::SourcePublication(_) => usize::MAX,
            _ => 0,
        }
    }
}
