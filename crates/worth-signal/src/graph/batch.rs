//! Atomic batches: every write of one commit, applied together under one
//! stamp. Writes are inputs, row snapshots with the keys they changed, the
//! clock, the ends of async attempts, and nodes leaving the graph.

use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, Crossing, HeapNodeStore, NodeStore, PTree, RegionLaw};

use crate::graph::node::NodeId;
use crate::graph::obligation::{Completion, CompletionToken};
use crate::graph::regions::NoRegions;
use crate::graph::source::SourceId;
use crate::time::Tick;

/// One key a commit changed in a source's rows.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RowChange<K> {
    /// The row at `key` was created or rewritten at the commit's stamp.
    Written { key: K },
    /// The row at `key` is gone.
    Removed { key: K },
}

/// Writes one commit applies together. Within a batch a later write to the
/// same input wins, and a later snapshot of the same source replaces an
/// earlier one while their changes add up.
pub struct Batch<K, V, R = Stamp, N = HeapNodeStore, G: RegionLaw = NoRegions>
where
    N: NodeStore<K, R, CountAndMaxStamp>,
{
    pub(crate) inputs: Vec<(NodeId, V)>,
    pub(crate) rows: Vec<Snapshot<K, R, N>>,
    pub(crate) crossings: Vec<(SourceId, Vec<Crossing<G>>)>,
    pub(crate) clock: Option<Tick>,
    pub(crate) completions: Vec<(NodeId, CompletionToken, Completion<V>)>,
    pub(crate) removals: Vec<NodeId>,
}

/// A source's rows as of a commit, and the keys the commit changed.
pub(crate) struct Snapshot<K, R, N>
where
    N: NodeStore<K, R, CountAndMaxStamp>,
{
    pub(crate) source: SourceId,
    pub(crate) rows: PTree<K, R, CountAndMaxStamp, N>,
    pub(crate) changes: Vec<RowChange<K>>,
}

impl<K, V, R, N: NodeStore<K, R, CountAndMaxStamp>, G: RegionLaw> Default for Batch<K, V, R, N, G> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K, V, R, N: NodeStore<K, R, CountAndMaxStamp>, G: RegionLaw> Batch<K, V, R, N, G> {
    pub fn new() -> Self {
        Self {
            inputs: Vec::new(),
            rows: Vec::new(),
            crossings: Vec::new(),
            clock: None,
            completions: Vec::new(),
            removals: Vec::new(),
        }
    }

    /// Sets an input node.
    pub fn set(&mut self, input: NodeId, value: V) -> &mut Self {
        self.inputs.push((input, value));
        self
    }

    /// Commits `rows` as the snapshot of `source`, with every key it
    /// changed since the last one. The snapshot is the caller's tree,
    /// cloned in O(1) and never copied: written rows must carry the commit
    /// stamp, removed rows must be gone, and rows the changes do not name
    /// must be as they were, which the commit checks for the keys named and
    /// for the snapshot's newest stamp. Each change names one key, as the
    /// source's [`SourceLayout`](crate::SourceLayout) lays keys out.
    pub fn rows(
        &mut self,
        source: SourceId,
        rows: PTree<K, R, CountAndMaxStamp, N>,
        changes: impl IntoIterator<Item = RowChange<K>>,
    ) -> &mut Self {
        let changes = changes.into_iter().collect();
        self.rows.push(Snapshot {
            source,
            rows,
            changes,
        });
        self
    }

    /// Names both images of every row of `source` the commit moved, as the
    /// graph's [`RegionLaw`] sees rows. Put them in the batch that carries
    /// the rows: each reader whose region one crosses recomputes, and
    /// nothing else about the change reaches a region read.
    pub fn crossings(&mut self, source: SourceId, changes: Vec<Crossing<G>>) -> &mut Self {
        self.crossings.push((source, changes));
        self
    }

    /// Moves the clock forward to `to`, waking gated nodes due by then.
    pub fn advance_clock(&mut self, to: Tick) -> &mut Self {
        self.clock = Some(to);
        self
    }

    /// Return the token issued by [Start](crate::Command::Start) for this node.
    /// A mismatched or superseded token refuses the commit. At the deadline
    /// or later a matching reply counts as a timeout, even on success.
    pub fn complete(
        &mut self,
        node: NodeId,
        token: CompletionToken,
        completion: Completion<V>,
    ) -> &mut Self {
        self.completions.push((node, token, completion));
        self
    }

    /// Removes `node` from the graph once every other write of the batch
    /// is applied. It stops reading anything and its obligation ends,
    /// cancelling an attempt the host was told to start. Every node whose
    /// last evaluation read it is invalidated and recomputes when next
    /// settled, so a reader that still reads it then is refused with
    /// [`Error::UnknownNode`](crate::Error::UnknownNode). Its id is refused
    /// from then on, and its slot may be reused by a later node under a new
    /// id. Only the graph committing the batch changes: a fork keeps the
    /// node. The commit is refused unless `node` is in the graph, and a
    /// node removed twice in one batch is unknown the second time.
    pub fn remove(&mut self, node: NodeId) -> &mut Self {
        self.removals.push(node);
        self
    }

    pub fn is_empty(&self) -> bool {
        self.inputs.is_empty()
            && self.rows.is_empty()
            && self.crossings.is_empty()
            && self.clock.is_none()
            && self.completions.is_empty()
            && self.removals.is_empty()
    }
}
