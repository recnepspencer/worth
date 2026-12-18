//! The push-on-change frontier and the advisory height order eager
//! settlement drains it in.
//!
//! The frontier lists the dirty nodes some change has actually reached: a
//! node a commit invalidated directly, a node just declared, and each dirty
//! reader of a node whose output moved past early cutoff. The rest of the
//! dirty cone is only possibly stale; when the frontier is drained, nothing
//! reached it, every read it recorded still holds, and settlement clears
//! its mark without evaluating it.
//!
//! The list only grows between eager settlements, may repeat a node and may
//! name one that settled since; visiting either is a no-op. A commit
//! compacts it once it passes twice the dirty nodes and a page, so it stays
//! within a constant factor of them however long eager settlement waits.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::graph::marks::Marks;
use crate::kernel::PAGE;

#[derive(Clone, Default)]
pub(super) struct Frontier {
    nodes: Vec<usize>,
}

impl Frontier {
    pub(super) fn push(&mut self, node: usize) {
        self.nodes.push(node);
    }

    pub(super) fn len(&self) -> usize {
        self.nodes.len()
    }

    /// The entries from `from` on, in push order.
    pub(super) fn since(&self, from: usize) -> &[usize] {
        self.nodes.get(from..).unwrap_or_default()
    }

    pub(super) fn truncate(&mut self, len: usize) {
        self.nodes.truncate(len);
    }

    pub(super) fn clear(&mut self) {
        self.nodes.clear();
    }

    /// Keeps only the entries from `from` on, then appends `rest`.
    pub(super) fn keep_since(&mut self, from: usize, rest: impl IntoIterator<Item = usize>) {
        self.nodes.drain(..from.min(self.nodes.len()));
        self.nodes.extend(rest);
    }

    /// Drops entries no visit would act on, and repeats, once the list has
    /// grown past twice the dirty nodes and a page. Only a commit compacts,
    /// never a settlement a refusal may undo.
    pub(super) fn bound(&mut self, marks: &Marks, forwarded: impl Fn(usize) -> bool) {
        if self.nodes.len() <= 2 * marks.count() + PAGE {
            return;
        }
        self.nodes.retain(|node| marks[*node] && !forwarded(*node));
        self.nodes.sort_unstable();
        self.nodes.dedup();
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.nodes.iter().copied()
    }
}

/// Frontier nodes ordered by advisory height, drained lowest first. A
/// node pushed below the level being drained joins that level: heights
/// only order the work, a low one costs a pull, never a wrong output. The
/// heap holds only the nodes pushed, so draining costs nothing per height
/// level, and it keeps its capacity, so a warm settlement allocates none.
#[derive(Default)]
pub(super) struct Levels {
    heap: BinaryHeap<Reverse<(u32, usize)>>,
    /// The level being drained: nothing lower is left.
    lowest: u32,
}

impl Levels {
    /// Feed new entries and return the lowest level in node order, once
    /// per node. A whole wave at one height needs no priority queue.
    pub(super) fn pop(
        &mut self,
        ready: &mut Vec<usize>,
        incoming: &[usize],
        height: impl Fn(usize) -> u32,
    ) -> bool {
        ready.clear();
        let level_of = |node| height(node).max(self.lowest);
        if self.heap.is_empty()
            && let Some((&first, rest)) = incoming.split_first()
        {
            let level = level_of(first);
            if rest.iter().all(|&node| level_of(node) == level) {
                self.lowest = level;
                ready.extend_from_slice(incoming);
                ready.sort_unstable();
                ready.dedup();
                return true;
            }
        }
        for &node in incoming {
            self.heap.push(Reverse((level_of(node), node)));
        }
        let Some(&Reverse((level, _))) = self.heap.peek() else {
            self.lowest = 0;
            return false;
        };
        self.lowest = level;
        while let Some(&Reverse((at, node))) = self.heap.peek()
            && at == level
        {
            self.heap.pop();
            ready.push(node);
        }
        // Reverse((height, node)) already pops each level in node order.
        ready.dedup();
        true
    }

    /// Every node still queued, emptying the queue.
    pub(super) fn drain(&mut self) -> impl Iterator<Item = usize> + '_ {
        self.lowest = 0;
        self.heap.drain().map(|Reverse((_, node))| node)
    }

    pub(super) fn clear(&mut self) {
        self.lowest = 0;
        self.heap.clear();
    }
}
