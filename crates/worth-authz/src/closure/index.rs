//! The closure index: an edge multiset and its transitive closure, kept in
//! persistent trees in both directions.

use std::collections::BTreeSet;

use worth_id::{EntityId, TableId};
use worth_ptree::{Count, Edit, HeapNodeStore, PTree, Summary};

/// A directed `(from, to)` pair.
pub(crate) type Pair = (EntityId, EntityId);

const FIRST: EntityId = EntityId::new(TableId::new(0), 0, 0);
const LAST: EntityId = EntityId::new(TableId::new(u32::MAX), u64::MAX, u32::MAX);

/// The default number of sources one delta may rederive before the index
/// rebuilds from its edges instead.
pub const DEFAULT_REDERIVE_BUDGET: usize = 1_024;

/// Transitive reachability over a directed graph, maintained under edge
/// deltas.
///
/// The index stores the edge multiset (so two facts producing the same edge
/// keep it until both are gone), every pair `(a, b)` such that a path of one
/// or more edges leads from `a` to `b`, and the same pairs reversed. Cloning
/// is O(1) and yields an independent snapshot.
///
/// [`apply`](Self::apply) adds edges incrementally and removes them by
/// delete-and-rederive: only sources that reached a dropped edge are
/// recomputed. When more sources than the rederive budget are affected, the
/// index rebuilds from its edges; either way the result is exactly the
/// closure a fresh rebuild produces.
#[derive(Clone, Debug)]
pub struct ClosureIndex {
    pub(crate) edges: PTree<Pair, u32, Count>,
    pub(crate) forward: PTree<Pair, (), Count>,
    pub(crate) backward: PTree<Pair, (), Count>,
    pub(crate) rederive_budget: usize,
}

impl Default for ClosureIndex {
    fn default() -> Self {
        Self::new()
    }
}

impl ClosureIndex {
    /// An index with no edges and [`DEFAULT_REDERIVE_BUDGET`].
    pub fn new() -> Self {
        Self {
            edges: PTree::new(HeapNodeStore::new()),
            forward: PTree::new(HeapNodeStore::new()),
            backward: PTree::new(HeapNodeStore::new()),
            rederive_budget: DEFAULT_REDERIVE_BUDGET,
        }
    }

    /// The closure of `edges`, built from scratch. A repeated edge counts
    /// once per occurrence.
    pub fn from_edges(edges: impl IntoIterator<Item = (EntityId, EntityId)>) -> Self {
        let mut index = Self::new();
        index.load_edges(edges.into_iter().collect());
        index
    }

    /// Rederiving more than `sources` sources in one delta rebuilds instead.
    #[must_use]
    pub fn with_rederive_budget(mut self, sources: usize) -> Self {
        self.rederive_budget = sources;
        self
    }

    /// Whether a path of one or more edges leads from `from` to `to`.
    pub fn reaches(&self, from: EntityId, to: EntityId) -> bool {
        let Ok(found) = self.forward.get(&(from, to));
        found.is_some()
    }

    /// Every entity `from` reaches, ascending.
    pub fn reachable_from(&self, from: EntityId) -> impl Iterator<Item = EntityId> {
        successors(&self.forward, from).into_iter()
    }

    /// Every entity that reaches `to`, ascending.
    pub fn reaching(&self, to: EntityId) -> impl Iterator<Item = EntityId> {
        successors(&self.backward, to).into_iter()
    }

    /// How many times the edge `from -> to` is present.
    pub fn edge_multiplicity(&self, from: EntityId, to: EntityId) -> u32 {
        let Ok(count) = self.edges.get(&(from, to));
        count.map_or(0, |count| *count)
    }

    /// Distinct edges present.
    pub fn edge_count(&self) -> usize {
        self.edges.len()
    }

    /// Reachable pairs.
    pub fn len(&self) -> usize {
        self.forward.len()
    }

    pub fn is_empty(&self) -> bool {
        self.forward.is_empty()
    }

    /// Every reachable pair, in ascending `(from, to)` order.
    pub fn pairs(&self) -> impl Iterator<Item = (EntityId, EntityId)> + '_ {
        self.forward.iter().map(|Ok((pair, ()))| pair)
    }

    /// Replaces the edge set with `edges` and the closure with theirs.
    fn load_edges(&mut self, edges: Vec<Pair>) {
        let mut counts = std::collections::BTreeMap::<Pair, u32>::new();
        for edge in edges {
            let count = counts.entry(edge).or_default();
            *count = count.saturating_add(1);
        }
        let fresh = counts
            .into_iter()
            .map(|(edge, count)| Edit::Put(edge, count));
        let Ok(edges) = PTree::new(HeapNodeStore::new()).edit_batch(fresh);
        self.edges = edges;
        self.rebuild();
    }

    /// Recomputes the whole closure from the edges.
    pub(super) fn rebuild(&mut self) {
        let mut sources: Vec<EntityId> = self.edges.iter().map(|Ok(((from, _), _))| from).collect();
        sources.dedup();
        let mut forward = Vec::new();
        let mut backward = Vec::new();
        for source in sources {
            for target in self.descendants(source) {
                forward.push(Edit::Put((source, target), ()));
                backward.push(Edit::Put((target, source), ()));
            }
        }
        let Ok(forward) = PTree::new(HeapNodeStore::new()).edit_batch(forward);
        let Ok(backward) = PTree::new(HeapNodeStore::new()).edit_batch(backward);
        (self.forward, self.backward) = (forward, backward);
        self.debug_assert_structure();
    }

    /// Every entity `source` reaches over the current edges, found by a walk
    /// of the edge tree (not the closure).
    pub(super) fn descendants(&self, source: EntityId) -> BTreeSet<EntityId> {
        let mut reached = BTreeSet::new();
        let mut pending = vec![source];
        while let Some(entity) = pending.pop() {
            for next in successors(&self.edges, entity) {
                if reached.insert(next) {
                    pending.push(next);
                }
            }
        }
        reached
    }

    /// The full structural invariant, checked in debug builds after every
    /// change: the two closure trees mirror each other, every edge is
    /// present, and the closure is closed under every edge.
    pub(super) fn debug_assert_structure(&self) {
        if !cfg!(debug_assertions) {
            return;
        }
        assert_eq!(
            self.forward.len(),
            self.backward.len(),
            "closure mirrors differ in size"
        );
        for Ok(((from, to), ())) in self.forward.iter() {
            let Ok(mirror) = self.backward.get(&(to, from));
            assert!(mirror.is_some(), "pair {from:?} -> {to:?} has no mirror");
        }
        for Ok(((from, to), count)) in self.edges.iter() {
            assert!(
                count > 0,
                "edge {from:?} -> {to:?} is kept with no occurrence"
            );
            assert!(
                self.reaches(from, to),
                "edge {from:?} -> {to:?} is not in the closure"
            );
            for beyond in successors(&self.forward, to) {
                assert!(
                    self.reaches(from, beyond),
                    "closure is not closed over edge {from:?} -> {to:?}"
                );
            }
        }
    }
}

/// The second coordinates of every pair whose first coordinate is `from`.
pub(crate) fn successors<V: Clone, S: Summary<Pair, V>>(
    tree: &PTree<Pair, V, S>,
    from: EntityId,
) -> Vec<EntityId> {
    let mut found = Vec::new();
    let Ok(_entered) = tree.visit(
        (from, FIRST)..=(from, LAST),
        |_| true,
        |(_, to), _| found.push(*to),
    );
    found
}
