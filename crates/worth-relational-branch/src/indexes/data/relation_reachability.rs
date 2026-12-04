//! The maintained closure of one recursive relation over live endpoints.
//!
//! The closure graph holds every live relation of the declared kind whose
//! endpoints are both live entities of the declared kind. A pair `(x, y)` is
//! present iff `y` is reachable from `x` in one or more steps, and it carries
//! the shortest such distance. Both orders are kept, so a point check reads
//! one ordered range from either end of a recursive segment.
//!
//! The stored value is a function of the edge set and the declared capacity
//! alone (closure and shortest distances are canonical), so incremental
//! maintenance and a cold rebuild of the same graph produce equal
//! generations.
//!
//! A closure whose graph exceeds the declared capacity is kept over budget:
//! it holds its edges and no pairs, and records the limit the canonical cold
//! build trips first. Readers fall back to walking the relation live, which
//! answers the same reachability; the first commit whose graph fits again
//! re-derives the closure and clears the mark. Capacity never refuses a
//! commit, so a revocation always lands.
use crate::identity::data::{EntityId, RelationId};
use serde::{Deserialize, Serialize};

pub mod closure;
mod commit;
pub mod edges;
mod rebuild;
#[cfg(test)]
mod budget_tests;
#[cfg(test)]
mod tests;

pub use closure::{ReachabilityCapacity, ReachabilityClosureStop};

/// Why a closure holds no pairs: the declared limit the canonical cold build
/// of its edges trips first.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub enum ReachabilityOverBudget {
    /// A shortest path is longer than the declared depth.
    Depth { maximum_depth: u32 },
    /// The closure would hold more than the declared pairs.
    Pairs { maximum_pairs: u64 },
}
pub use edges::ReachabilityEdges;

/// A closure-graph vertex or edge key: plain, ordered, copyable data.
pub trait ClosureKey: Copy + Ord + std::fmt::Debug + Send + Sync + 'static {}
impl<T: Copy + Ord + std::fmt::Debug + Send + Sync + 'static> ClosureKey for T {}

/// Distances from one vertex to every vertex on the other side of a pair.
pub type ReachabilityRow<V = EntityId> = im::OrdMap<V, u32>;

/// The maintained closure of a graph whose edges are produced by keys `K`
/// (relations, or relation-derived product edges) between vertices `V`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReachabilityGraph<K: ClosureKey = RelationId, V: ClosureKey = EntityId> {
    edges: ReachabilityEdges<K, V>,
    /// `x -> y -> d(x, y)` for every `y` reachable from `x`.
    descendants: im::OrdMap<V, ReachabilityRow<V>>,
    /// `y -> x -> d(x, y)`: the same pairs keyed by their far end.
    ancestors: im::OrdMap<V, ReachabilityRow<V>>,
    pairs: u64,
    /// Set while the graph exceeds the declared capacity; the pair maps are
    /// then empty and readers walk the relation live.
    over_budget: Option<ReachabilityOverBudget>,
}

/// The closure of one recursive relation over its live endpoints.
pub type RelationReachabilityIndex = ReachabilityGraph<RelationId, EntityId>;

impl<K: ClosureKey, V: ClosureKey> Default for ReachabilityGraph<K, V> {
    fn default() -> Self {
        Self {
            edges: ReachabilityEdges::default(),
            descendants: im::OrdMap::new(),
            ancestors: im::OrdMap::new(),
            pairs: 0,
            over_budget: None,
        }
    }
}

/// Which end of a pair a range read starts from.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub enum ReachabilityDirection {
    /// Entities reachable from the root (`root -> .. -> y`).
    Descendants,
    /// Entities the root is reachable from (`x -> .. -> root`).
    Ancestors,
}

impl<K: ClosureKey, V: ClosureKey> ReachabilityGraph<K, V> {
    pub fn is_empty(&self) -> bool {
        self.pairs == 0 && self.edges.relation_count() == 0 && self.over_budget.is_none()
    }

    /// The exceeded limit while the closure is over budget; `None` while it
    /// holds every pair.
    pub const fn over_budget(&self) -> Option<ReachabilityOverBudget> {
        self.over_budget
    }

    pub const fn pair_count(&self) -> u64 {
        self.pairs
    }

    pub fn edges(&self) -> &ReachabilityEdges<K, V> {
        &self.edges
    }

    /// The ordered range of one root: every entity on the requested side of
    /// it with its shortest distance. A root outside the closure graph has
    /// an empty range.
    pub fn row(&self, root: V, direction: ReachabilityDirection) -> Option<&ReachabilityRow<V>> {
        match direction {
            ReachabilityDirection::Descendants => self.descendants.get(&root),
            ReachabilityDirection::Ancestors => self.ancestors.get(&root),
        }
    }

    /// The shortest distance from `from` to `to`, if `to` is reachable.
    pub fn distance(&self, from: V, to: V) -> Option<u32> {
        self.descendants.get(&from)?.get(&to).copied()
    }

    /// Every `(from, to, distance)` pair in canonical order.
    pub fn iter_pairs(&self) -> impl Iterator<Item = (V, V, u32)> + '_ {
        self.descendants
            .iter()
            .flat_map(|(from, row)| row.iter().map(move |(to, d)| (*from, *to, *d)))
    }

    /// Bytes the persistent maps own: three scalar axes per edge plus two
    /// copies of every pair.
    pub fn owned_bytes(&self) -> u64 {
        let pair = std::mem::size_of::<(V, V, u32)>() as u64;
        self.edges
            .owned_bytes()
            .saturating_add(self.pairs.saturating_mul(pair.saturating_mul(2)))
    }

    /// Both pair orders hold the same pairs, the count matches, and the edge
    /// orders agree. Linear in the stored pairs and edges; it does not
    /// re-derive the closure.
    pub fn structurally_consistent(
        &self,
        lane: &crate::storage::substrate::maintenance::ReconstructionLane<'_>,
    ) -> bool {
        let listed = |rows: &im::OrdMap<V, ReachabilityRow<V>>| {
            rows.values().map(|row| row.len() as u64).sum::<u64>()
        };
        self.edges.consistent(lane)
            && (self.over_budget.is_none() || self.pairs == 0)
            && listed(&self.descendants) == self.pairs
            && listed(&self.ancestors) == self.pairs
            && self.descendants.values().all(|row| !row.is_empty())
            && self.ancestors.values().all(|row| !row.is_empty())
            && self.iter_pairs().all(|(from, to, depth)| {
                depth >= 1
                    && self
                        .ancestors
                        .get(&to)
                        .and_then(|row| row.get(&from))
                        .is_some_and(|mirrored| *mirrored == depth)
            })
    }

    /// The closure invariant, checked against the edge set by a fresh BFS
    /// from every source: an exact closure equals it; an over-budget one
    /// holds no pairs while the full closure exceeds the recorded limit.
    /// Reconstruction-lane audits only: its cost is the whole closure.
    pub fn consistent(
        &self,
        lane: &crate::storage::substrate::maintenance::ReconstructionLane<'_>,
    ) -> bool {
        let unbounded = ReachabilityCapacity {
            maximum_depth: u32::MAX,
            maximum_pairs: u64::MAX,
        };
        let mut free = |_| Ok::<(), ()>(());
        let Ok(rebuilt) = Self::from_edges(self.edges.clone(), unbounded, &mut free) else {
            return false;
        };
        let exceeds = |limit: ReachabilityOverBudget| match limit {
            ReachabilityOverBudget::Depth { maximum_depth } => rebuilt
                .iter_pairs()
                .any(|(_, _, depth)| depth > maximum_depth),
            ReachabilityOverBudget::Pairs { maximum_pairs } => rebuilt.pair_count() > maximum_pairs,
        };
        self.edges.consistent(lane)
            && match self.over_budget {
                None => rebuilt == *self,
                Some(limit) => self.pairs == 0 && self.descendants.is_empty() && exceeds(limit),
            }
    }
}
