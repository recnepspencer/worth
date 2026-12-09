//! Reading a graph without settling it, and choosing whom it wakes.

use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, NodeStore, Stamped};

use crate::graph::memo::TierTwoCache;
use crate::graph::node::{EvaluationMode, NodeId};
use crate::graph::source::SourceId;
use crate::graph::Graph;
use crate::time::Tick;
use crate::Error;

impl<K, V, R, N> Graph<K, V, R, N>
where
    K: Ord + Clone + Send + Sync,
    V: Clone + PartialEq + Send + Sync,
    R: Stamped + Clone + PartialEq + Send + Sync,
    N: NodeStore<K, R, CountAndMaxStamp, Handle: Send + Sync, Error: Send> + Clone + Send + Sync,
{
    /// The Tier-2 memo this graph consults, as it stands now.
    pub fn cache(&self) -> Option<&TierTwoCache<K, V, R>> {
        self.branch.cache.as_ref()
    }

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

    /// The earliest tick at which a gated node asked to be evaluated again.
    pub fn next_wake(&self) -> Option<Tick> {
        self.branch.wakes.first().map(|(tick, _)| tick)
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

    /// The output `node` last settled to, current or not.
    pub fn peek(&self, node: NodeId) -> Result<Option<&V>, Error<N::Error>> {
        self.check(node)?;
        let slot = self.branch.slots.get(node.index());
        Ok(slot.ok_or(Error::UnknownNode { node })?.value.as_ref())
    }

    /// `None` for an input.
    pub fn mode(&self, node: NodeId) -> Result<Option<EvaluationMode>, Error<N::Error>> {
        self.check(node)?;
        Ok(self
            .schema
            .derived(node.index())
            .map(|derived| derived.mode()))
    }

    /// A copy of the row at `key` of `source` in the committed snapshot.
    pub fn row(&self, source: SourceId, key: &K) -> Result<Option<R>, Error<N::Error>> {
        if source.index() >= self.branch.sources.len() {
            return Err(Error::UnknownSource { source });
        }
        self.row_at(source.index(), key)
    }
}
