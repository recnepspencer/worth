//! The one vocabulary of declared schema laws: how a relation's graph
//! behaves, what deleting an endpoint does, how a group's name continues
//! when its members regroup, and how concurrent field edits merge.
//!
//! Declarations, lowering and refusals all name these types, so a law means
//! the same thing from the declaring macro to the engine's refusal.

use worth_id::TableId;

/// What deleting a relation's target does to the edges pointing at it.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum DeleteRule {
    /// Refuse the delete while edges of the relation still point at it.
    Block,
    /// Delete the sources pointing at it too, recursively.
    Cascade,
    /// Drop the edges and keep both entities.
    Detach,
}

/// One native graph integrity law a relation may declare.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum GraphLaw {
    /// At most this many outgoing / incoming edges per endpoint.
    Cardinality {
        max_out: Option<u64>,
        max_in: Option<u64>,
    },
    /// No directed cycle.
    Acyclic,
    /// No edge from an entity to itself.
    NoSelfEdge,
    /// At most one edge per `(from, to)`, phantom-guarded under MVCC.
    UniqueEdge,
    /// The delete rule for endpoints.
    OnDelete(DeleteRule),
    /// Endpoints may live in different disclosure scopes; without it both
    /// endpoints share a scope.
    CrossContext,
    /// Every edge `a -> b` has its mirror `b -> a`; writing one writes both.
    Symmetric,
    /// Every entity has exactly one outgoing and one incoming edge, so the
    /// relation partitions entities into closed orbits.
    Orbit,
    /// Every connected component (orbit) holds at most this many entities.
    OrbitLimit(u64),
    /// Both endpoints live in the same partition.
    SamePartition,
    /// Every live target keeps at least this many incoming edges.
    MinReachability(u64),
    /// Every target stays reachable, through the relation, from an entity
    /// of this root table.
    ReachableFrom(TableId),
    /// The source owns the target: deleting the source deletes its owned
    /// targets, recursively, in the same commit.
    Owned,
}

impl GraphLaw {
    /// The law's position in declaration order, below 16: a declaration
    /// can record the laws it has seen in a `u16` and refuse a repeat in a
    /// constant.
    pub const fn ordinal(self) -> u8 {
        match self {
            Self::Cardinality { .. } => 0,
            Self::Acyclic => 1,
            Self::NoSelfEdge => 2,
            Self::UniqueEdge => 3,
            Self::OnDelete(_) => 4,
            Self::CrossContext => 5,
            Self::Symmetric => 6,
            Self::Orbit => 7,
            Self::OrbitLimit(_) => 8,
            Self::SamePartition => 9,
            Self::MinReachability(_) => 10,
            Self::ReachableFrom(_) => 11,
            Self::Owned => 12,
        }
    }

    /// The breach a write against this law is refused with.
    pub const fn breach(self) -> GraphBreach {
        match self {
            Self::Cardinality { .. } => GraphBreach::Cardinality,
            Self::Acyclic => GraphBreach::Acyclicity,
            Self::NoSelfEdge => GraphBreach::SelfEdge,
            Self::UniqueEdge => GraphBreach::Uniqueness,
            Self::OnDelete(_) | Self::Owned => GraphBreach::BlockedDelete,
            Self::CrossContext => GraphBreach::CrossContext,
            Self::Symmetric => GraphBreach::Symmetry,
            Self::Orbit | Self::OrbitLimit(_) => GraphBreach::Orbit,
            Self::SamePartition => GraphBreach::SamePartition,
            Self::MinReachability(_) | Self::ReachableFrom(_) => GraphBreach::MinReachability,
        }
    }
}

/// Which graph law a write broke: the refusal-side name of a [`GraphLaw`].
/// [`GraphBreach::Uniqueness`] also names a breached unique key.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum GraphBreach {
    Cardinality,
    Acyclicity,
    SelfEdge,
    Uniqueness,
    BlockedDelete,
    CrossContext,
    Symmetry,
    Orbit,
    SamePartition,
    MinReachability,
}

impl GraphBreach {
    /// The breach in consumer terms, never a Rust identifier.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Cardinality => "cardinality",
            Self::Acyclicity => "acyclicity",
            Self::SelfEdge => "no-self-edge",
            Self::Uniqueness => "uniqueness",
            Self::BlockedDelete => "blocked-delete",
            Self::CrossContext => "same-context",
            Self::Symmetry => "symmetry",
            Self::Orbit => "orbit",
            Self::SamePartition => "same-partition",
            Self::MinReachability => "minimum-reachability",
        }
    }
}

/// Which successor of a regrouping keeps a group's identity: the closed
/// three-rule continuity model. A scheme lists rules in order and the first
/// that identifies a unique successor decides.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ContinuityRule {
    /// The successor holding the group's anchor member continues it. When
    /// the anchor itself is gone, the least surviving former member (by
    /// name) anchors it instead, so removing the anchor never orphans it.
    #[default]
    Anchor,
    /// The successor sharing the most former members (boundary edges)
    /// continues it; a tie goes to the successor whose least member name is
    /// smallest.
    Boundary,
    /// The successor the producer tags with the group's own role continues
    /// it; none or several such successors continue nothing.
    ProducerRole,
}

/// How concurrent edits of one field merge structurally.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum MergeLaw {
    /// `(base, ours, theirs)`: one side's change wins, two changes conflict.
    #[default]
    ThreeWay,
    /// Signed deltas add: concurrent increments both land.
    DeltaSum,
    /// Never merged automatically: a change the source brings, one-sided
    /// or not, escalates to an explicit resolution.
    Manual,
    /// Two changes keep the later logical write (the higher stamp).
    LastWriterWins,
    /// A set: concurrent additions both land; a member leaves only when a
    /// side removed it and the other kept it.
    AdditiveSet,
    /// A value beats a clear and a clear beats absence; two different
    /// values conflict.
    PreferRicher,
}
