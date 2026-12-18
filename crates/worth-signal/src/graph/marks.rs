//! The dirty cone: one mark per node, beside whether the node is eager, a
//! count of the marks raised, and a log of the lazy nodes marked since the
//! log was last emptied, all in pages forks share. Marked eager nodes need no log: the branch lists them
//! in its dirty eager set, which settlement already keeps. Whether any node
//! is marked is one comparison; listing the marked lazy nodes reads only
//! the log, never a clean node's flag. Marking an eager node writes its
//! flag alone, as before there was a log, and a lazy one also one log
//! entry; clearing writes the flag. The log empties for free when the last
//! lazy mark clears and is compacted once it grows past twice the lazy
//! marks, so it stays within a constant factor of them and a branch that
//! marks and settles one cone again and again allocates nothing once warm.
//! A fork copies one pointer per vector, and a branch copies a page, its
//! table and the directory the first time it writes there after a fork.
//! The verified cone walk reads and raises marks through [`NodeFlags`]; the
//! counts, the log entries and the log's bound move only by the verified
//! mark transitions. There is one mark per node slot, so a node past the
//! end is never asked about; it would read as unmarked and lazy.

use std::ops::Index;

use crate::graph::narrow::low_u32;
use crate::graph::paged::Paged;
use crate::kernel::{
    any_marked, declare_mark, lazy_listed, log_bound, mark_step, LogBound, Mark, MarkCounts,
    NodeFlags, PAGE,
};

#[derive(Clone, Default)]
pub(crate) struct Marks {
    nodes: Paged<Mark>,
    counts: MarkCounts,
    /// Every marked lazy node in the first `logged` entries, in marking
    /// order; those entries may repeat a node or name one cleared since.
    /// The entries after them are spare, kept for the next marks.
    log: Paged<u32>,
    logged: usize,
}

impl Marks {
    /// How many nodes there are, marked or not.
    pub(crate) fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Adds a node, not marked, declared `eager` or not.
    pub(crate) fn push(&mut self, eager: bool) {
        self.nodes.push(Mark {
            marked: false,
            eager,
        });
    }

    /// Declares the unmarked `node` anew, as `eager` or not.
    pub(super) fn declare(&mut self, node: usize, eager: bool) {
        let Some(&mark) = self.nodes.get(node) else {
            return;
        };
        debug_assert!(!mark.marked, "declared node {node} is marked");
        let next = declare_mark(mark, eager);
        if next != mark
            && let Some(entry) = self.nodes.get_mut(node)
        {
            *entry = next;
        }
    }

    /// Whether `node` was last declared eager.
    pub(super) fn declared_eager(&self, node: usize) -> bool {
        self.nodes.get(node).is_some_and(|mark| mark.eager)
    }

    /// How many nodes are marked.
    pub(crate) fn count(&self) -> usize {
        self.counts.marked
    }

    /// Whether any node is marked.
    pub(crate) fn any(&self) -> bool {
        any_marked(self.counts)
    }

    /// The marked lazy nodes, in node order: the logged nodes still marked
    /// and still lazy, sorted and each once. A logged slot may since have
    /// been vacated and taken by an eager node, which the dirty eager set
    /// lists instead. Costs O(m log m) for m marked lazy nodes, since the
    /// log holds at most twice them and one page more.
    pub(super) fn lazy_sorted(&self) -> Vec<usize> {
        let mut marked: Vec<usize> = self
            .log
            .iter()
            .take(self.logged)
            .map(|&node| worth_id::u32_to_usize(node))
            .filter(|node| self.nodes.get(*node).is_some_and(|mark| lazy_listed(*mark)))
            .collect();
        marked.sort_unstable();
        marked.dedup();
        marked
    }

    /// Marks or clears `node`, writing nothing if it already is `marked`.
    pub(crate) fn set(&mut self, node: usize, marked: bool) {
        let Some(&mark) = self.nodes.get(node) else {
            return;
        };
        let step = mark_step(mark, marked, self.counts);
        if step.mark == mark {
            return;
        }
        if let Some(entry) = self.nodes.get_mut(node) {
            entry.marked = step.mark.marked;
        }
        self.counts = step.counts;
        if step.logs {
            self.write(self.logged, node);
            self.logged += 1;
        }
        if step.rebound {
            self.bound();
        }
    }

    /// Empties the log once no lazy node is marked, and compacts one grown
    /// past twice the marked lazy nodes and a page. Each compaction at least
    /// halves the log, and the marks and clears since the last one pay for
    /// it.
    fn bound(&mut self) {
        match log_bound(self.logged, self.counts.lazy) {
            LogBound::Empty => self.logged = 0,
            LogBound::Compact => self.compact(),
            LogBound::Keep => {}
        }
    }

    /// Rewrites the log as the marked lazy nodes, each once, in node order.
    fn compact(&mut self) {
        let marked = self.lazy_sorted();
        for (at, node) in marked.iter().enumerate() {
            self.write(at, *node);
        }
        self.logged = marked.len();
    }

    fn write(&mut self, at: usize, node: usize) {
        let entry = low_u32(node);
        match self.log.get_mut(at) {
            Some(spare) => *spare = entry,
            None => self.log.push(entry),
        }
    }

    /// Whether the counts are the marks raised, the log names every lazy
    /// node marked, and the log is within its bound.
    pub(super) fn log_agrees(&self) -> bool {
        let raised = self.nodes.iter().filter(|mark| mark.marked).count();
        let lazy_raised = self
            .nodes
            .iter()
            .filter(|mark| mark.marked && !mark.eager)
            .count();
        let lazy = self.counts.lazy;
        let bounded = self.logged <= 2 * lazy + PAGE;
        raised == self.counts.marked
            && lazy_raised == lazy
            && self.lazy_sorted().len() == lazy
            && bounded
    }
}

impl NodeFlags for Marks {
    fn flag(&self, at: usize) -> bool {
        self.nodes.get(at).is_some_and(|mark| mark.marked)
    }

    fn raise(&mut self, at: usize) {
        self.set(at, true);
    }
}

impl Index<usize> for Marks {
    type Output = bool;

    #[inline]
    fn index(&self, node: usize) -> &bool {
        self.nodes.get(node).map_or(&false, |mark| &mark.marked)
    }
}
