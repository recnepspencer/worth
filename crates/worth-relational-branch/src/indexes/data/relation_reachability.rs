//! The maintained closure of one recursive relation over live endpoints.
//!
//! The closure graph holds every live relation of the declared kind whose
//! endpoints are both live entities of the declared kind. A pair `(x, y)` is
//! present iff `y` is reachable from `x` in one or more steps, and it carries
//! the shortest such distance. Both orders are kept, so a point check reads
//! one ordered range from either end of a recursive segment.
//!
//! The stored value is a function of the edge set alone (closure and shortest
//! distances are canonical), so incremental maintenance and a cold rebuild of
//! the same graph produce equal generations.
use crate::identity::data::EntityId;
use serde::{Deserialize, Serialize};

pub mod closure;
pub mod edges;
mod rebuild;
#[cfg(test)]
mod tests;

pub use closure::{ReachabilityCapacity, ReachabilityClosureStop};
pub use edges::ReachabilityEdges;

/// Distances from one entity to every entity on the other side of a pair.
pub type ReachabilityRow = im::OrdMap<EntityId, u32>;

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelationReachabilityIndex {
    edges: ReachabilityEdges,
    /// `x -> y -> d(x, y)` for every `y` reachable from `x`.
    descendants: im::OrdMap<EntityId, ReachabilityRow>,
    /// `y -> x -> d(x, y)`: the same pairs keyed by their far end.
    ancestors: im::OrdMap<EntityId, ReachabilityRow>,
    pairs: u64,
}

/// Which end of a pair a range read starts from.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub enum ReachabilityDirection {
    /// Entities reachable from the root (`root -> .. -> y`).
    Descendants,
    /// Entities the root is reachable from (`x -> .. -> root`).
    Ancestors,
}

impl RelationReachabilityIndex {
    pub fn is_empty(&self) -> bool {
        self.pairs == 0 && self.edges.relation_count() == 0
    }

    pub const fn pair_count(&self) -> u64 {
        self.pairs
    }

    pub fn edges(&self) -> &ReachabilityEdges {
        &self.edges
    }

    /// The ordered range of one root: every entity on the requested side of
    /// it with its shortest distance. A root outside the closure graph has
    /// an empty range.
    pub fn row(
        &self,
        root: EntityId,
        direction: ReachabilityDirection,
    ) -> Option<&ReachabilityRow> {
        match direction {
            ReachabilityDirection::Descendants => self.descendants.get(&root),
            ReachabilityDirection::Ancestors => self.ancestors.get(&root),
        }
    }

    /// The shortest distance from `from` to `to`, if `to` is reachable.
    pub fn distance(&self, from: EntityId, to: EntityId) -> Option<u32> {
        self.descendants.get(&from)?.get(&to).copied()
    }

    /// Every `(from, to, distance)` pair in canonical order.
    pub fn iter_pairs(&self) -> impl Iterator<Item = (EntityId, EntityId, u32)> + '_ {
        self.descendants
            .iter()
            .flat_map(|(from, row)| row.iter().map(move |(to, d)| (*from, *to, *d)))
    }

    /// Bytes the persistent maps own: three scalar axes per edge plus two
    /// copies of every pair.
    pub fn owned_bytes(&self) -> u64 {
        let pair = std::mem::size_of::<(EntityId, EntityId, u32)>() as u64;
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
        let listed = |rows: &im::OrdMap<EntityId, ReachabilityRow>| {
            rows.values().map(|row| row.len() as u64).sum::<u64>()
        };
        self.edges.consistent(lane)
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
    /// from every source. Reconstruction-lane audits only: its cost is the
    /// whole closure.
    pub fn consistent(
        &self,
        lane: &crate::storage::substrate::maintenance::ReconstructionLane<'_>,
    ) -> bool {
        let mut rebuilt = Self {
            edges: self.edges.clone(),
            ..Self::default()
        };
        let unbounded = ReachabilityCapacity {
            maximum_depth: u32::MAX,
            maximum_pairs: u64::MAX,
        };
        let mut free = |_| Ok::<(), ()>(());
        rebuilt.edges.consistent(lane)
            && rebuilt.rederive_all(unbounded, &mut free).is_ok()
            && rebuilt == *self
    }
}
