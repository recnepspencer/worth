//! What a derived node's computation reads through: every read answers from
//! the graph's current state and records the dependency it creates.

use std::ops::RangeInclusive;

use worth_id::Stamp;

use crate::graph::aspect::AspectMask;
use crate::graph::dependency::Dep;
use crate::graph::node::NodeId;
use crate::graph::source::SourceId;
use crate::graph::Graph;
use crate::obligation::Serving;

/// Why a read could not answer now. Return it with `?`: the graph settles
/// what the read waited for and evaluates the node again, or records that
/// the node has no output yet.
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
}

/// The reads of one evaluation.
pub struct Reads<'g, K, V> {
    graph: &'g Graph<K, V>,
    deps: Vec<Dep<K>>,
}

impl<'g, K: Ord + Clone + Send + Sync, V: Clone + PartialEq + Send + Sync> Reads<'g, K, V> {
    pub(crate) fn new(graph: &'g Graph<K, V>) -> Self {
        Self {
            graph,
            deps: Vec::new(),
        }
    }

    pub(crate) fn into_deps(self) -> Vec<Dep<K>> {
        self.deps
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
        let slot = self
            .graph
            .nodes
            .get(index)
            .ok_or(Pending(Wait::UnknownNode(node)))?;
        if self.graph.marks[index] {
            return Err(Pending(Wait::Blocked(index)));
        }
        let seen = if tolerant {
            slot.stamps.tolerant
        } else {
            slot.stamps.exact
        };
        self.deps.push(Dep::Node {
            node: index,
            seen,
            tolerant,
        });
        slot.value.as_ref().ok_or(Pending(Wait::Unavailable))
    }

    /// The row at `key`, if any, consuming only `aspects` of it: writes to
    /// its other aspects do not re-evaluate the reader.
    pub fn row(
        &mut self,
        source: SourceId,
        key: &K,
        aspects: AspectMask,
    ) -> Result<Option<V>, Pending> {
        let rows = &self.source(source)?.rows;
        let Ok(row) = rows.get(key);
        self.deps.push(Dep::Row {
            source: source.index(),
            key: key.clone(),
            aspects,
            read_at: self.graph.revision,
            present: row.is_some(),
        });
        Ok(row.map(|row| row.value.clone()))
    }

    /// Calls `each` for every row in `range`, in key order, recording one
    /// range dependency however many rows it holds. Returns the row count.
    pub fn scan(
        &mut self,
        source: SourceId,
        range: RangeInclusive<&K>,
        mut each: impl FnMut(&K, &V),
    ) -> Result<u64, Pending> {
        let rows = &self.source(source)?.rows;
        let (low, high) = range.into_inner();
        let Ok(seen) = rows.range_summary(low..=high);
        let Ok(_entered) = rows.visit(low..=high, |_| true, |key, row| each(key, &row.value));
        self.deps.push(Dep::Range {
            source: source.index(),
            low: low.clone(),
            high: high.clone(),
            seen,
        });
        Ok(seen.count())
    }

    fn source(&self, source: SourceId) -> Result<&'g crate::graph::source::Source<K, V>, Pending> {
        self.graph
            .sources
            .get(source.index())
            .ok_or(Pending(Wait::UnknownSource(source)))
    }

    /// The revision the reads answer at.
    pub fn revision(&self) -> Stamp {
        self.graph.revision
    }
}
