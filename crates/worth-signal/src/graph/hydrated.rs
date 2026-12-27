//! Which nodes hydration started clean since the last commit, and at which
//! revision: the nodes a later subset hydration may read outside its own
//! parts. Until a commit or a producer declaration, nothing can change a
//! node hydration started, so each still stands exactly as its exporter
//! settled it; the first of either forgets them all. Persistent, so a fork
//! shares the set whole and either side copies only the path it changes.
//!
//! A declaration, unlike a commit, moves nodes at the revision they may
//! already have changed at, so from then until the next commit a change
//! stamp no longer names one output: it may be an exporter's from before.

use worth_id::Stamp;

use crate::graph::ordered_set::OrderedSet;

#[derive(Clone, Default)]
pub(crate) struct Hydrated {
    /// The revision the nodes were hydrated at, while no commit followed.
    revision: Option<Stamp>,
    nodes: OrderedSet<usize>,
    /// The last revision at which nodes were moved without advancing it.
    moved_within: Option<Stamp>,
}

impl Hydrated {
    /// Records `nodes` as hydrated at `revision`. Nodes hydrated at an
    /// earlier revision no longer stand: what moved the revision did not
    /// show them as of it.
    pub(crate) fn admit(&mut self, revision: Stamp, nodes: impl IntoIterator<Item = usize>) {
        if self.revision != Some(revision) {
            self.revision = Some(revision);
            self.nodes = OrderedSet::new();
        }
        self.nodes.insert_all(nodes);
    }

    /// Forgets every node, whose readers are to move without `revision`
    /// advancing: a producer took their key over, or a host runs them again.
    pub(super) fn move_within(&mut self, revision: Stamp) {
        self.forget();
        self.moved_within = Some(revision);
    }

    /// Whether an output changing at `revision` now gets a change stamp
    /// that another output of its node may have had.
    pub(super) fn moved_within(&self, revision: Stamp) -> bool {
        self.moved_within == Some(revision)
    }

    /// Forgets every node: a commit may have changed any of them.
    pub(crate) fn forget(&mut self) {
        if self.revision.take().is_some() {
            self.nodes = OrderedSet::new();
        }
    }

    /// Whether `node` was hydrated at `revision` with no commit since.
    pub(super) fn stands(&self, revision: Stamp, node: usize) -> bool {
        self.revision == Some(revision) && self.nodes.contains(&node)
    }
}
