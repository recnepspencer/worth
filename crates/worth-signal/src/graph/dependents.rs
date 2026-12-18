//! For each node, the nodes whose last evaluation read it: the paged
//! lists the verified cone walk follows, and beside them where each reader
//! sits in its upstream's list, so unlinking one reader of a node a
//! thousand nodes read finds it in O(log n) rather than by a scan. Both are
//! shared by a fork and copied a page or a path at a time.

use std::ops::Range;

use worth_ptree::{Count, Edit, HeapNodeStore, PTree};

use crate::graph::paged::Paged;
use crate::kernel::swap_remove_plan;

#[derive(Clone)]
pub(crate) struct Dependents {
    lists: Paged<Paged<usize>>,
    /// `(upstream, reader)` to the reader's place in the upstream's list.
    at: PTree<(usize, usize), usize, Count>,
}

impl Default for Dependents {
    fn default() -> Self {
        Self {
            lists: Paged::default(),
            at: PTree::new(HeapNodeStore::new()),
        }
    }
}

impl Dependents {
    /// The lists, as the cone walk reads them.
    pub(super) fn lists(&self) -> &Paged<Paged<usize>> {
        &self.lists
    }

    pub(crate) fn len(&self) -> usize {
        self.lists.len()
    }

    /// Adds a node no node reads yet.
    pub(super) fn push_node(&mut self) {
        self.lists.push(Paged::default());
    }

    /// Records that `reader` reads `upstream`, which it did not.
    pub(crate) fn link(&mut self, upstream: usize, reader: usize) {
        // Every node has a list, so `upstream` always finds one.
        let Some(list) = self.lists.get_mut(upstream) else {
            return;
        };
        let Ok(at) = self.at.insert((upstream, reader), list.len());
        self.at = at;
        list.push(reader);
    }

    /// Records that `reader` no longer reads `upstream`: the last reader
    /// of `upstream` takes its place, by the verified swap-remove plan that
    /// keeps every list and the place index each other's inverse.
    pub(crate) fn unlink(&mut self, upstream: usize, reader: usize) {
        let Ok(found) = self.at.get(&(upstream, reader));
        let Some(place) = found.map(|place| *place) else {
            return;
        };
        // A placed reader's upstream has a list holding it at `place`, so
        // the list and its last entry are always found.
        let Some(list) = self.lists.get_mut(upstream) else {
            return;
        };
        let plan = swap_remove_plan(place, list.len());
        let Some(&moved) = list.get(plan.last) else {
            return;
        };
        list.swap_remove(place);
        let mut edits = vec![Edit::Remove((upstream, reader))];
        if plan.moves {
            edits.push(Edit::Put((upstream, moved), place));
        }
        let Ok(at) = self.at.edit_batch(edits);
        self.at = at;
    }

    /// Unlinks and returns every reader of `upstream`.
    pub(crate) fn take(&mut self, upstream: usize) -> Paged<usize> {
        let readers = self
            .lists
            .get_mut(upstream)
            .map(std::mem::take)
            .unwrap_or_default();
        let edits = readers
            .iter()
            .map(|reader| Edit::Remove((upstream, *reader)));
        let Ok(at) = self.at.edit_batch(edits);
        self.at = at;
        readers
    }

    /// The readers of `node`, in list order; none for a node past the end.
    #[inline]
    pub(crate) fn of(&self, node: usize) -> impl Iterator<Item = usize> + '_ {
        self.lists
            .get(node)
            .into_iter()
            .flat_map(Paged::iter)
            .copied()
    }

    /// The place index visits (upstream, reader) in key order. For
    /// each reader this must consume its sorted, distinct upstreams
    /// exactly once. Matching places and lengths also rules out stray
    /// or duplicate entries in the dependent lists.
    pub(super) fn assert_edges(&self, upstreams: &[usize], mut by_reader: Vec<Range<usize>>) {
        let listed: usize = self.lists.iter().map(Paged::len).sum();
        assert_eq!(listed, self.at.len(), "dependent places drifted");
        assert_eq!(upstreams.len(), listed, "unindexed node read");
        let Ok(_) = self.at.visit(
            ..,
            |_| true,
            |edge @ &(upstream, reader), &place| {
                assert_eq!(
                    by_reader
                        .get_mut(reader)
                        .and_then(Iterator::next)
                        .and_then(|at| upstreams.get(at)),
                    Some(&upstream),
                    "dependent edge {edge:?} drifted"
                );
                assert_eq!(
                    self.lists.get(upstream).and_then(|list| list.get(place)),
                    Some(&reader),
                    "wrong dependent place for {edge:?}"
                );
            },
        );
    }
}
