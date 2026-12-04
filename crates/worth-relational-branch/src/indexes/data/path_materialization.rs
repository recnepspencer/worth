//! The maintained closure of one authorization path's product graph.
//!
//! A path of `n` steps has stage entities `w0 (principal) .. wn (scope)`.
//! Its product graph has a departure layer `2i` for every stage `i` and an
//! interior layer `2i + 1` for every closure step `i`:
//!
//! * a single step `i` joins `(x, 2i) -> (y, 2i + 2)` for every live
//!   relation of its kind oriented `x -> y` between live stage entities;
//! * a closure step `i` (`R+`) adds, for the same relations, `(x, 2i) ->
//!   (y, 2i + 1)`, `(x, 2i + 1) -> (y, 2i + 1)` and `(x, 2i + 1) -> (y, 2i +
//!   2)`: a path from layer `2i` to layer `2i + 2` takes one or more `R`
//!   edges, entering and leaving the interior only through them;
//! * an inclusive closure step (`R*`) adds the identity `(x, 2i) -> (x, 2i +
//!   2)` for every live entity `x` of its kind.
//!
//! So the path reaches scope `s` from principal `p` iff the closure holds
//! `((p, 0), (s, 2n))`, and stage entity `y` may follow stage entity `x` at
//! step `i` iff `(y, 2i + 2)` is reachable from `(x, 2i)` in one step's
//! layers. The closure is the same delete-and-rederive kernel as a
//! relation's own closure, over these vertices.
use super::relation_reachability::{ReachabilityDirection, ReachabilityGraph, ReachabilityRow};
use crate::identity::data::{EntityId, RelationId};
use serde::{Deserialize, Serialize};
use std::ops::Bound;

/// One entity at one product layer. Ordered layer first, so one layer of a
/// row is one contiguous range.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub struct PathVertex {
    pub layer: u16,
    pub entity: EntityId,
}

/// What produced one product edge.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub enum PathEdgeKey {
    /// A live relation, in one of the product slots its kind fills
    /// (`4 * step + {0: hop, 1: enter, 2: loop, 3: leave}`).
    Relation { relation: RelationId, slot: u32 },
    /// An inclusive closure step's identity edge for one live entity.
    Identity { entity: EntityId, step: u16 },
}

pub type PathMaterializationGraph = ReachabilityGraph<PathEdgeKey, PathVertex>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathMaterializationIndex {
    graph: PathMaterializationGraph,
    steps: u16,
}

impl PathMaterializationIndex {
    pub fn new(steps: u16) -> Self {
        Self {
            graph: PathMaterializationGraph::default(),
            steps,
        }
    }

    pub fn from_graph(graph: PathMaterializationGraph, steps: u16) -> Self {
        Self { graph, steps }
    }

    pub const fn steps(&self) -> u16 {
        self.steps
    }

    /// The departure layer of stage `stage`.
    pub const fn departure(stage: u16) -> u16 {
        stage.saturating_mul(2)
    }

    /// The interior layer of closure step `step`.
    pub const fn interior(step: u16) -> u16 {
        step.saturating_mul(2).saturating_add(1)
    }

    /// The scope layer.
    pub const fn last_layer(&self) -> u16 {
        Self::departure(self.steps)
    }

    pub fn graph(&self) -> &PathMaterializationGraph {
        &self.graph
    }

    pub fn graph_mut(&mut self) -> &mut PathMaterializationGraph {
        &mut self.graph
    }

    pub fn is_empty(&self) -> bool {
        self.graph.is_empty()
    }

    pub const fn pair_count(&self) -> u64 {
        self.graph.pair_count()
    }

    pub fn owned_bytes(&self) -> u64 {
        self.graph.owned_bytes()
    }

    /// The vertex a principal-side (`Descendants`) or scope-side
    /// (`Ancestors`) read of `root` starts from.
    pub const fn projected_root(&self, root: EntityId, direction: ReachabilityDirection) -> PathVertex {
        match direction {
            ReachabilityDirection::Descendants => PathVertex {
                layer: 0,
                entity: root,
            },
            ReachabilityDirection::Ancestors => PathVertex {
                layer: self.last_layer(),
                entity: root,
            },
        }
    }

    /// Every vertex reachable from principal `root` (`Descendants`), or that
    /// reaches scope `root` (`Ancestors`), with its distance.
    pub fn row(
        &self,
        root: EntityId,
        direction: ReachabilityDirection,
    ) -> Option<&ReachabilityRow<PathVertex>> {
        self.graph.row(self.projected_root(root, direction), direction)
    }

    /// The product distance from principal `from` to scope `to`, if the
    /// path reaches `to` from `from`.
    pub fn distance(&self, from: EntityId, to: EntityId) -> Option<u32> {
        self.graph.distance(
            self.projected_root(from, ReachabilityDirection::Descendants),
            self.projected_root(to, ReachabilityDirection::Ancestors),
        )
    }

    /// The entities of one layer of a row, ascending, with their distances.
    pub fn layer(
        row: Option<&ReachabilityRow<PathVertex>>,
        layer: u16,
    ) -> impl Iterator<Item = (EntityId, u32)> + '_ {
        let low = Bound::Included(PathVertex {
            layer,
            entity: EntityId::new(worth_foundational::facade::PartitionId(0), 0, 0),
        });
        let high = match layer.checked_add(1) {
            Some(next) => Bound::Excluded(PathVertex {
                layer: next,
                entity: EntityId::new(worth_foundational::facade::PartitionId(0), 0, 0),
            }),
            None => Bound::Unbounded,
        };
        row.into_iter()
            .flat_map(move |row| row.range((low, high)))
            .map(|(vertex, depth)| (vertex.entity, *depth))
    }

    /// Both orders agree and the count matches (see the closure's own
    /// structural check).
    pub fn structurally_consistent(
        &self,
        lane: &crate::storage::substrate::maintenance::ReconstructionLane<'_>,
    ) -> bool {
        self.graph.structurally_consistent(lane)
            && self.graph.iter_pairs().all(|(from, to, _)| {
                from.layer <= self.last_layer() && to.layer <= self.last_layer()
            })
    }

    /// The closure invariant against the product edges (reconstruction
    /// audits only).
    pub fn consistent(
        &self,
        lane: &crate::storage::substrate::maintenance::ReconstructionLane<'_>,
    ) -> bool {
        self.structurally_consistent(lane) && self.graph.consistent(lane)
    }
}
