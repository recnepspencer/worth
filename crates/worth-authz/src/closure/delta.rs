//! Edge deltas, validated into a plan before the index changes.

use std::collections::BTreeMap;

use worth_id::EntityId;
use worth_ptree::{Count, Edit, PTree};

use super::index::Pair;
use crate::Error;

/// Edges to add and remove in one step, such as the membership or relation
/// rows one commit wrote and deleted.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ClosureDelta {
    added: Vec<Pair>,
    removed: Vec<Pair>,
}

impl ClosureDelta {
    pub fn new() -> Self {
        Self::default()
    }

    /// One more occurrence of `from -> to`.
    pub fn add(&mut self, from: EntityId, to: EntityId) -> &mut Self {
        self.added.push((from, to));
        self
    }

    /// One fewer occurrence of `from -> to`, which must be present.
    pub fn remove(&mut self, from: EntityId, to: EntityId) -> &mut Self {
        self.removed.push((from, to));
        self
    }

    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty()
    }
}

/// What one delta did to an index.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ClosureUpdate {
    pub(crate) dropped_edges: usize,
    pub(crate) fresh_edges: usize,
    pub(crate) rederived_sources: usize,
    pub(crate) rebuilt: bool,
}

impl ClosureUpdate {
    /// Edges whose last occurrence the delta removed.
    pub fn dropped_edges(&self) -> usize {
        self.dropped_edges
    }

    /// Edges the delta made present.
    pub fn fresh_edges(&self) -> usize {
        self.fresh_edges
    }

    /// Sources recomputed by delete-and-rederive.
    pub fn rederived_sources(&self) -> usize {
        self.rederived_sources
    }

    /// Whether more sources than the budget were affected, so the index
    /// rebuilt its closure from the edges.
    pub fn rebuilt(&self) -> bool {
        self.rebuilt
    }
}

/// A delta resolved against the current edge counts.
pub(crate) struct EdgePlan {
    /// New counts of edges that were present before, `0` meaning removed.
    pub(crate) retained: Vec<(Pair, u32)>,
    /// Edges whose last occurrence goes away.
    pub(crate) dropped: Vec<Pair>,
    /// Edges absent before, with their new counts.
    pub(crate) fresh: Vec<(Pair, u32)>,
}

impl EdgePlan {
    /// Resolves `delta`, refusing before any effect if it removes an edge
    /// more often than it is present.
    pub(crate) fn of(edges: &PTree<Pair, u32, Count>, delta: &ClosureDelta) -> Result<Self, Error> {
        let mut net = BTreeMap::<Pair, i64>::new();
        for &edge in &delta.added {
            *net.entry(edge).or_default() += 1;
        }
        for &edge in &delta.removed {
            *net.entry(edge).or_default() -= 1;
        }
        let mut plan = Self {
            retained: Vec::new(),
            dropped: Vec::new(),
            fresh: Vec::new(),
        };
        for ((from, to), change) in net {
            let Ok(present) = edges.get(&(from, to));
            let before = i64::from(present.map_or(0, |count| *count));
            let after = before + change;
            if after < 0 {
                return Err(Error::UnknownEdge { from, to });
            }
            let after = u32::try_from(after).map_err(|_| Error::EdgeOverflow { from, to })?;
            match (before, after) {
                (0, 0) => {}
                (0, _) => plan.fresh.push(((from, to), after)),
                (_, 0) => {
                    plan.dropped.push((from, to));
                    plan.retained.push(((from, to), 0));
                }
                _ if change != 0 => plan.retained.push(((from, to), after)),
                _ => {}
            }
        }
        Ok(plan)
    }

    /// The edge-tree edits for every edge that was present before.
    pub(crate) fn retained_edits(&self) -> impl Iterator<Item = Edit<Pair, u32>> + '_ {
        self.retained.iter().map(|&(edge, count)| match count {
            0 => Edit::Remove(edge),
            _ => Edit::Put(edge, count),
        })
    }

    /// The edge-tree edits making every fresh edge present.
    pub(crate) fn fresh_edits(&self) -> impl Iterator<Item = Edit<Pair, u32>> + '_ {
        self.fresh
            .iter()
            .map(|&(edge, count)| Edit::Put(edge, count))
    }
}
