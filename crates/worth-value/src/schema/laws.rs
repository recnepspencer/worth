//! The one vocabulary of declared schema laws: how a relation's graph
//! behaves, what deleting an endpoint does, how a group's name continues
//! when its members regroup, and how concurrent field edits merge.
//!
//! Declarations, lowering and refusals all name these types, so a law means
//! the same thing from the declaring macro to the engine's refusal.

use worth_id::{EntityId, ScopeKey, TableId};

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

/// The rows one check of a scoped invariant reads.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum InvariantScope {
    /// One row.
    Row(EntityId),
    /// Every owned child of one parent, over the invariant's owner edge.
    ChildrenOf(EntityId),
    /// Every row of the table placed in one disclosure scope.
    Partition(ScopeKey),
    /// Every row of the table.
    Table,
    /// The affected rows with prior images, including deletions.
    Changed,
}

/// The most hops a followed path takes.
pub const MAX_FOLLOW_HOPS: usize = 4;

/// A row a movement changed, where it stood before the movement or where
/// it stands after: its disclosure scope and, for an owned row, its parent.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ChangedRow {
    pub entity: EntityId,
    pub scope: ScopeKey,
    pub parent: Option<EntityId>,
}

impl ChangedRow {
    pub fn new(entity: EntityId, scope: ScopeKey) -> Self {
        Self {
            entity,
            scope,
            parent: None,
        }
    }

    #[must_use]
    pub fn with_parent(self, parent: EntityId) -> Self {
        Self {
            parent: Some(parent),
            ..self
        }
    }
}

/// How a branch's ref moves.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum RefMove {
    /// A commit sealed on the branch: an action, a pick, a reapplied
    /// merge, an adoption, a firing, a reconcile or a program transition.
    Commit,
    /// A merge commit.
    Merge,
    /// The ref moves forward to the source head; no commit is made.
    FastForward,
    /// An undo or a redo: the ref moves to a commit it already has.
    Rewind,
    /// A commit sealed on the branch that reverts an earlier one.
    Revert,
}

/// Which way a walk, or an invariant reading along a relation, follows
/// the relation's edges.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum EdgeDirection {
    /// From an edge's source to its target.
    Out,
    /// From an edge's target to its source.
    In,
    /// Both ways.
    Both,
}

/// Failure from validating a followed invariant path's structural route laws.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FollowRouteFault {
    /// Fewer than 1 or more than [`MAX_FOLLOW_HOPS`] hops.
    HopCount,
    /// A hop requested [`EdgeDirection::Both`] instead of a single direction.
    BidirectionalHop,
    /// A hop's oriented relation endpoints do not join the current node to the next.
    EndpointMismatch { hop: usize },
    /// The same `(relation, direction)` route appeared more than once.
    DuplicateRoute,
}

/// Validates the shared structural route laws of one followed path:
/// 1. Hop count in `1..=MAX_FOLLOW_HOPS`.
/// 2. Each hop follows a single direction (`Out` or `In`, never `Both`).
/// 3. Each hop's oriented relation endpoints join the current node to `next`.
/// 4. The `(relation, direction)` route is not already present in `seen`.
///
/// Callers supply `resolve` to look up a relation's `(from, to)` endpoints
/// (preserving crate-specific missing-relation diagnostics) and `visit` for
/// any per-hop boundary checks after endpoint continuity passes. Returns the
/// final node reached on success.
pub fn validate_follow_route<R, N, E>(
    (start, declared_depth): (N, usize),
    hops: &[(R, EdgeDirection, N)],
    seen: &mut std::collections::BTreeSet<Vec<(R, EdgeDirection)>>,
    resolve: impl Fn(usize, R) -> Result<(N, N), E>,
    on_fault: impl Fn(FollowRouteFault) -> E,
    mut visit: impl FnMut(usize, N) -> Result<(), E>,
) -> Result<N, E>
where
    R: Copy + Ord,
    N: Copy + Eq,
{
    if !(1..=MAX_FOLLOW_HOPS).contains(&declared_depth) || declared_depth != hops.len() {
        return Err(on_fault(FollowRouteFault::HopCount));
    }
    let mut from = start;
    let mut route = Vec::with_capacity(hops.len());
    for (index, &(relation, direction, next)) in hops.iter().enumerate() {
        let (rel_from, rel_to) = resolve(index, relation)?;
        let joins = match direction {
            EdgeDirection::Out => (rel_from, rel_to),
            EdgeDirection::In => (rel_to, rel_from),
            EdgeDirection::Both => return Err(on_fault(FollowRouteFault::BidirectionalHop)),
        };
        if joins != (from, next) {
            return Err(on_fault(FollowRouteFault::EndpointMismatch { hop: index }));
        }
        visit(index, next)?;
        route.push((relation, direction));
        from = next;
    }
    if !seen.insert(route) {
        return Err(on_fault(FollowRouteFault::DuplicateRoute));
    }
    Ok(from)
}
