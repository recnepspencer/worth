//! Lean visited facts and the reservation that remains with their backing.
use crate::execution::RelationalExecutionDenialCause;
use crate::identity::data::KindId;
use crate::visibility::materialization::read_records::projection::{
    RelationalEntityMetadata, RelationalRelationMetadata,
};
use worth_execution::ExecutionMemoryReservation;
use worth_foundational::facade::RelationDirection;

/// Maximum admitted shortest-path depth and number of distinct reached nodes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PinnedStructuralWalkBudget {
    pub maximum_depth: usize,
    pub maximum_nodes: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PinnedStructuralWalkLimit {
    Depth,
    Nodes,
}

/// Exhaustion retains observations and work, without presenting an incomplete
/// set of structural facts as a complete walk.
#[derive(Debug)]
pub enum BoundedPinnedStructuralWalk {
    Complete(PinnedStructuralWalk),
    BudgetExhausted {
        limit: PinnedStructuralWalkLimit,
        reads: PinnedStructuralWalkReads,
        work_units: usize,
    },
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
/// Actual acquired lists and metadata, independent of private work and request cost.
pub struct PinnedStructuralWalkReads {
    pub adjacency_lists: usize,
    pub relation_records: usize,
    pub entity_records: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// A live entity acquired from the exact pinned root, with minimum root distance.
pub struct PinnedStructuralWalkVisit {
    pub entity: RelationalEntityMetadata,
    pub distance: usize,
    /// Actual discovery witness. Canonical seed ordering breaks root ties;
    /// every visit is reached from this supplied root at its minimum distance.
    pub root: crate::identity::data::EntityId,
}

/// Complete canonical structural facts, retaining their original allocation backing.
pub struct PinnedStructuralWalk {
    pub(super) runtime_identity: u64,
    pub(super) entity_kind: KindId,
    pub(super) relation_kind: KindId,
    pub(super) direction: RelationDirection,
    pub(super) root_count: usize,
    pub(super) visits: Vec<PinnedStructuralWalkVisit>,
    pub(super) relations: Vec<RelationalRelationMetadata>,
    pub(super) reads: PinnedStructuralWalkReads,
    pub(super) work: usize,
    // The vectors must drop before their original reservation.
    pub(super) _retention: Option<ExecutionMemoryReservation>,
}

pub trait PinnedStructuralWalkOwnerPort: Sized {
    fn from_aggregate_orbit(
        runtime_identity: u64,
        entity_kind: KindId,
        relation_kind: KindId,
        visits: Vec<PinnedStructuralWalkVisit>,
        relations: Vec<RelationalRelationMetadata>,
    ) -> Self;
}

impl PinnedStructuralWalkOwnerPort for PinnedStructuralWalk {
    /// Internal lowered view of a funded aggregate traversal. Its owning
    /// aggregate retains the result reservation.
    fn from_aggregate_orbit(
        runtime_identity: u64,
        entity_kind: KindId,
        relation_kind: KindId,
        visits: Vec<PinnedStructuralWalkVisit>,
        relations: Vec<RelationalRelationMetadata>,
    ) -> Self {
        Self {
            runtime_identity,
            entity_kind,
            relation_kind,
            direction: RelationDirection::Forward,
            root_count: 1,
            visits,
            relations,
            reads: PinnedStructuralWalkReads::default(),
            work: 0,
            _retention: None,
        }
    }
}

impl PinnedStructuralWalk {
    #[cfg(test)]
    pub(crate) fn retained_memory(&self) -> Option<&ExecutionMemoryReservation> {
        self._retention.as_ref()
    }

    pub fn visits(&self) -> &[PinnedStructuralWalkVisit] {
        &self.visits
    }

    pub fn relations(&self) -> &[RelationalRelationMetadata] {
        &self.relations
    }

    pub const fn reads(&self) -> PinnedStructuralWalkReads {
        self.reads
    }

    pub const fn work_units(&self) -> usize {
        self.work
    }
}

impl std::fmt::Debug for PinnedStructuralWalk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PinnedStructuralWalk")
            .field("visits", &self.visits)
            .field("relations", &self.relations)
            .field("reads", &self.reads)
            .finish()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// A complete walk returns no facts when any of these conditions refuses it.
pub enum PinnedStructuralWalkDenialKind {
    Read(RelationalExecutionDenialCause),
    KindUnavailable,
    EndpointUnavailable,
    WrongEntityKind,
    WorkLimitExceeded,
    DistanceOverflow,
}

impl From<RelationalExecutionDenialCause> for PinnedStructuralWalkDenialKind {
    fn from(cause: RelationalExecutionDenialCause) -> Self {
        Self::Read(cause)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// The original refusal with observations and private work already performed.
pub struct PinnedStructuralWalkDenial {
    pub kind: PinnedStructuralWalkDenialKind,
    /// The record the walk reached and found missing or not live, when that
    /// is why it refused `EndpointUnavailable`.
    pub endpoint: Option<crate::identity::data::EntityId>,
    pub reads: PinnedStructuralWalkReads,
    pub work: usize,
}

impl std::fmt::Display for PinnedStructuralWalkDenial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "pinned structural walk refused: {:?}", self.kind)
    }
}

impl std::error::Error for PinnedStructuralWalkDenial {}
