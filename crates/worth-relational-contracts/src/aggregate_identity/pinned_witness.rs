//! Structural evidence carried by a complete aggregate read of one pinned image.
use crate::graph_member::key::NativeMemberKey;
use crate::identity::data::primitives::{KindId, VersionId};
use crate::identity::data::record_ids::EntityId;
use crate::validation::data::structural_read::StructuralRelationRecord;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PinnedAggregateReadOptions {
    pub include_successor_walk_edges: bool,
    pub include_touched_revision_witness: bool,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum RelationalAdjacencyDirection {
    Outgoing,
    Incoming,
}

/// Effective revision of the exact live entity generation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EntityRevision {
    pub kind: KindId,
    pub effective_at: VersionId,
}

/// The kind-specific structural revision, including an uninitialized adjacency.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AdjacencyRevision {
    pub relation_kind: KindId,
    pub revision: Option<VersionId>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RelationEdgeStep {
    Stored(StructuralRelationRecord),
    Derived {
        source: NativeMemberKey,
        target: NativeMemberKey,
    },
}

#[derive(Debug, Default)]
pub struct PinnedAggregateTouchedWitness {
    /// Starts at the least member key and includes the closing edge.
    pub ordered_walk_edges: Vec<RelationEdgeStep>,
    /// Live records actually consulted, ordered by entity ID.
    pub touched_entities: Vec<(EntityId, EntityRevision)>,
    /// Physical source lists consulted, including empty lists.
    pub touched_adjacencies: Vec<(EntityId, RelationalAdjacencyDirection, AdjacencyRevision)>,
}
