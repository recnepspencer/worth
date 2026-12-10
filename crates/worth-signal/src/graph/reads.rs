//! What a derived node's computation reads through: every read answers from
//! the graph's current state and records the dependency it creates.
//!
//! Rows are read straight out of the committed snapshot: a row read lends
//! the row in place and a scan hands each row by reference, so a
//! computation copies a row only if it chooses to.

use std::ops::{Deref, RangeInclusive};

use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, HeapNodeStore, NodeStore, Stamped};

use crate::graph::aspect::AspectMask;
use crate::graph::dependency::Dep;
use crate::graph::node::NodeId;
use crate::graph::obligation::Serving;
use crate::graph::source::{SourceId, SourceState};
use crate::graph::Graph;

/// Why a read could not answer now. Return it with `?`: the graph settles
/// what the read waited for and evaluates the node again, or records that
/// the node has no output yet, or refuses the settlement if a row could not
/// be read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pending(pub(crate) Wait);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Wait {
    /// The node read is not up to date yet.
    Blocked(usize),
    /// The node read has no output.
    Unavailable,
    UnknownNode(NodeId),
    UnknownSource(SourceId),
    /// A row snapshot could not be read; the reads keep the store's error.
    SourceRead,
}

/// The reads of one evaluation.
pub struct Reads<'g, K, V, R = Stamp, N = HeapNodeStore>
where
    N: NodeStore<K, R, CountAndMaxStamp>,
{
    graph: &'g Graph<K, V, R, N>,
    deps: Vec<Dep<K>>,
    /// The first row read that failed. Once set, every row read fails and
    /// the evaluation is refused whatever the computation returns.
    failure: Option<N::Error>,
}

impl<'g, K, V, R, N> Reads<'g, K, V, R, N>
where
    K: Ord + Clone + Send + Sync,
    V: Clone + PartialEq + Send + Sync,
    R: Stamped + Clone + PartialEq + Send + Sync,
    N: NodeStore<K, R, CountAndMaxStamp, Handle: Send + Sync, Error: Send> + Clone + Send + Sync,
{
    pub(crate) fn new(graph: &'g Graph<K, V, R, N>) -> Self {
        Self {
            graph,
            deps: Vec::new(),
            failure: None,
        }
    }

    /// The recorded reads, or the store error that refuses them.
    pub(crate) fn finish(self) -> Result<Vec<Dep<K>>, N::Error> {
        match self.failure {
            Some(error) => Err(error),
            None => Ok(self.deps),
        }
    }

    /// The exact current output of `node`: any change to it re-evaluates
    /// the reader. An async node's output is its result while it may be
    /// served, fresh or stale.
    pub fn get(&mut self, node: NodeId) -> Result<&'g V, Pending> {
        self.node(node, false)
    }

    /// What `node` serves now, which for an async node tells a loading or
    /// failed result from a ready or stale one. Reading an async node makes
    /// the reader wait on it: the graph asks the host to run it.
    pub fn serving(&mut self, node: NodeId) -> Result<Serving<'g, V>, Pending> {
        match self.node(node, false) {
            Ok(_) | Err(Pending(Wait::Unavailable)) => Ok(self.graph.served(node.index())),
            Err(pending) => Err(pending),
        }
    }

    /// The current output of `node`, re-evaluating the reader only when the
    /// node moves beyond its declared tolerance.
    pub fn get_within_tolerance(&mut self, node: NodeId) -> Result<&'g V, Pending> {
        self.node(node, true)
    }

    fn node(&mut self, node: NodeId, tolerant: bool) -> Result<&'g V, Pending> {
        let index = node.index();
        let graph = self.graph;
        let slot = match graph.branch.slots.get(index) {
            Some(slot) if graph.check(node).is_ok() => slot,
            _ => return Err(Pending(Wait::UnknownNode(node))),
        };
        if graph.branch.marks[index] {
            return Err(Pending(Wait::Blocked(index)));
        }
        self.deps.push(Dep::Node {
            node: index,
            seen: graph.change_stamp(index, tolerant),
            tolerant,
        });
        slot.value.as_ref().ok_or(Pending(Wait::Unavailable))
    }

    /// The row at `key`, if any, lent in place, consuming only `aspects`
    /// of it: writes to its other aspects do not re-evaluate the reader.
    pub fn row(
        &mut self,
        source: SourceId,
        key: &K,
        aspects: AspectMask,
    ) -> Result<Option<impl Deref<Target = R> + use<'g, K, V, R, N>>, Pending> {
        let rows = &self.source(source)?.rows;
        let row = rows.get(key).map_err(|error| self.fail(error))?;
        self.deps.push(Dep::Row {
            source: source.index(),
            key: key.clone(),
            aspects,
            read_at: self.graph.branch.revision,
            present: row.is_some(),
        });
        Ok(row)
    }

    /// Calls `each` for every row in `range`, in key order, recording one
    /// range dependency however many rows it holds. Returns the row count.
    pub fn scan(
        &mut self,
        source: SourceId,
        range: RangeInclusive<&K>,
        each: impl FnMut(&K, &R),
    ) -> Result<u64, Pending> {
        let rows = &self.source(source)?.rows;
        let (low, high) = range.into_inner();
        let seen = rows
            .range_summary(low..=high)
            .and_then(|seen| rows.visit(low..=high, |_| true, each).map(|_| seen))
            .map_err(|error| self.fail(error))?;
        self.deps.push(Dep::Range {
            source: source.index(),
            low: low.clone(),
            high: high.clone(),
            seen,
        });
        Ok(seen.count())
    }

    fn source(&self, source: SourceId) -> Result<&'g SourceState<K, R, N>, Pending> {
        if self.failure.is_some() {
            return Err(Pending(Wait::SourceRead));
        }
        self.graph
            .branch
            .sources
            .get(source.index())
            .ok_or(Pending(Wait::UnknownSource(source)))
    }

    /// Keeps the first store error and refuses the read.
    fn fail(&mut self, error: N::Error) -> Pending {
        self.failure.get_or_insert(error);
        Pending(Wait::SourceRead)
    }

    /// The revision the reads answer at.
    pub fn revision(&self) -> Stamp {
        self.graph.branch.revision
    }
}
