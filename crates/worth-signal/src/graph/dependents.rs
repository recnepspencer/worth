//! For each node, the nodes whose last evaluation read it: the paged
//! lists the verified cone walk follows, and beside them where each reader
//! sits in its upstream's list, so unlinking one reader of a node a
//! thousand nodes read finds it in O(log n) rather than by a scan. Both are
//! shared by a fork and copied a page or a path at a time.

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

    pub(crate) fn iter(&self) -> impl Iterator<Item = &Paged<usize>> {
        self.lists.iter()
    }

    /// The readers of `node`, in list order; none for a node past the end.
    pub(crate) fn of(&self, node: usize) -> impl Iterator<Item = usize> + '_ {
        self.lists
            .get(node)
            .into_iter()
            .flat_map(Paged::iter)
            .copied()
    }

    /// Whether every reader's recorded place is its place, and every
    /// reader has one.
    pub(super) fn places_agree(&self) -> bool {
        let edges: usize = self.lists.iter().map(Paged::len).sum();
        let placed = self.at.iter().all(|entry| {
            let Ok(((upstream, reader), place)) = entry;
            self.lists.get(upstream).and_then(|list| list.get(place)) == Some(&reader)
        });
        edges == self.at.len() && placed
    }
}
