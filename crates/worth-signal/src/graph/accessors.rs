//! Reading a graph without settling it, and choosing whom it wakes.

use worth_id::Stamp;
use worth_ptree::RegionLaw;

use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::node::{EvaluationMode, NodeId};
use crate::graph::source::SourceId;
use crate::graph::Graph;
use crate::time::Tick;
use crate::Error;

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
    /// Asks for a wake whenever `node` may have changed: every commit whose
    /// dirty cone reaches it lists it in
    /// [`Invalidation::woken`](crate::Invalidation::woken).
    pub fn subscribe(&mut self, node: NodeId) -> Result<(), Error<N::Error>> {
        self.check(node)?;
        self.branch.subscribed.set(node.index(), true);
        Ok(())
    }

    pub fn unsubscribe(&mut self, node: NodeId) -> Result<(), Error<N::Error>> {
        self.check(node)?;
        self.branch.subscribed.set(node.index(), false);
        Ok(())
    }

    /// The stamp of the last commit.
    pub fn revision(&self) -> Stamp {
        self.branch.revision
    }

    /// The clock as the last commit advanced it.
    pub fn clock(&self) -> Tick {
        self.branch.clock
    }

    /// Earliest actionable gate, timeout, retry or serving expiry, rounded
    /// up to the next whole tick when the boundary has a fractional part.
    pub fn next_wake(&self) -> Option<Tick> {
        self.branch
            .wakes
            .first()
            .and_then(|(tick, _)| tick.ceiling())
    }

    /// The nodes declared and not removed.
    pub fn len(&self) -> usize {
        self.branch.live
    }

    pub fn is_empty(&self) -> bool {
        self.branch.live == 0
    }

    /// Whether `node` is up to date at the current revision.
    pub fn is_current(&self, node: NodeId) -> Result<bool, Error<N::Error>> {
        self.check(node)?;
        Ok(!self.branch.marks[node.index()])
    }

    /// Whether any node is not up to date at the current revision: one
    /// comparison, whatever the node count. A removed node never counts.
    pub fn has_marked(&self) -> bool {
        self.branch.marks.any()
    }

    /// Every node not up to date at the current revision, in node order:
    /// exactly the live nodes [`Graph::is_current`] calls not current.
    /// Reads only the dirty eager set and a log of the marked lazy nodes,
    /// never a clean node, then sorts them: O(m log m) for m marked nodes,
    /// whatever the node count.
    pub fn marked(&self) -> Vec<NodeId> {
        let mut marked = self.branch.marks.lazy_sorted();
        marked.extend(self.branch.eager_marked.iter().copied());
        marked.sort_unstable();
        marked.into_iter().map(|node| self.id(node)).collect()
    }

    /// The last displayable output, including a held formula but excluding
    /// an expired stale result.
    pub fn peek(&self, node: NodeId) -> Result<Option<&V>, Error<N::Error>> {
        self.check(node)?;
        Ok(self.displayed(node.index()).map(|(value, _)| value))
    }

    /// A formula may display a held or stale value. Preserve that distinction
    /// through ordinary reads so a downstream request still requires freshness.
    pub(super) fn displayed(&self, node: usize) -> Option<(&V, bool)> {
        if !self.branch.obligations.is_empty()
            && self
                .schema
                .derived(node)
                .is_some_and(|d| d.asynchronous.is_some())
        {
            return match self.served(node) {
                super::Serving::Ready(v) => Some((v, false)),
                super::Serving::StaleWhileRevalidating(v) => Some((v, true)),
                super::Serving::Loading | super::Serving::Failed => None,
            };
        }
        let slot = self.branch.slots.get(node)?;
        Some((slot.value.as_ref()?, slot.withheld()))
    }

    /// `None` for an input.
    pub fn mode(&self, node: NodeId) -> Result<Option<EvaluationMode>, Error<N::Error>> {
        self.check(node)?;
        Ok(self
            .schema
            .derived(node.index())
            .map(|derived| derived.mode()))
    }

    /// A copy of the row at `key` of `source` in the committed snapshot:
    /// the entry holding it, as the source's layout says.
    pub fn row(&self, source: SourceId, key: &K) -> Result<Option<R>, Error<N::Error>> {
        if source.index() >= self.branch.sources.len() {
            return Err(Error::UnknownSource { source });
        }
        self.row_at(source.index(), key)
    }
}
