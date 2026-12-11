//! The push-on-change frontier and the advisory height buckets eager
//! settlement drains it through.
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

use crate::graph::marks::Marks;
use crate::kernel::PAGE;

#[derive(Clone, Default)]
pub(crate) struct Frontier {
    nodes: Vec<usize>,
}

impl Frontier {
    pub(crate) fn push(&mut self, node: usize) {
        self.nodes.push(node);
    }

    pub(crate) fn len(&self) -> usize {
        self.nodes.len()
    }

    /// The entries from `from` on, in push order.
    pub(crate) fn since(&self, from: usize) -> &[usize] {
        self.nodes.get(from..).unwrap_or_default()
    }

    pub(crate) fn truncate(&mut self, len: usize) {
        self.nodes.truncate(len);
    }

    pub(crate) fn clear(&mut self) {
        self.nodes.clear();
    }

    /// Keeps only the entries from `from` on, then appends `rest`.
    pub(crate) fn keep_since(&mut self, from: usize, rest: impl IntoIterator<Item = usize>) {
        self.nodes.drain(..from.min(self.nodes.len()));
        self.nodes.extend(rest);
    }

    /// Drops entries no visit would act on, and repeats, once the list has
    /// grown past twice the dirty nodes and a page. Only a commit compacts,
    /// never a settlement a refusal may undo.
    pub(crate) fn bound(&mut self, marks: &Marks, forwarded: impl Fn(usize) -> bool) {
        if self.nodes.len() <= 2 * marks.count() + PAGE {
            return;
        }
        self.nodes.retain(|node| marks[*node] && !forwarded(*node));
        self.nodes.sort_unstable();
        self.nodes.dedup();
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.nodes.iter().copied()
    }
}

/// Frontier nodes bucketed by advisory height, drained lowest first. A
/// node pushed below the level being drained joins that level: heights
/// only order the work, a low one costs a pull, never a wrong output. The
/// buckets keep their capacity, so a warm settlement allocates none.
#[derive(Default)]
pub(crate) struct Levels {
    buckets: Vec<Vec<usize>>,
    /// No bucket below this one holds a node.
    lowest: usize,
}

impl Levels {
    pub(crate) fn push(&mut self, height: u32, node: usize) {
        let level = worth_id::u32_to_usize(height).max(self.lowest);
        if self.buckets.len() <= level {
            self.buckets.resize_with(level + 1, Vec::new);
        }
        if let Some(bucket) = self.buckets.get_mut(level) {
            bucket.push(node);
        }
    }

    /// Moves the lowest non-empty bucket into `ready`, sorted and each node
    /// once; `false` once every bucket is empty.
    pub(crate) fn pop(&mut self, ready: &mut Vec<usize>) -> bool {
        while let Some(bucket) = self.buckets.get_mut(self.lowest) {
            if bucket.is_empty() {
                self.lowest += 1;
                continue;
            }
            ready.append(bucket);
            ready.sort_unstable();
            ready.dedup();
            return true;
        }
        self.lowest = 0;
        false
    }

    /// Every node still bucketed, emptying the buckets.
    pub(crate) fn drain(&mut self) -> impl Iterator<Item = usize> + '_ {
        self.lowest = 0;
        self.buckets.iter_mut().flat_map(|bucket| bucket.drain(..))
    }

    pub(crate) fn clear(&mut self) {
        self.lowest = 0;
        self.buckets.iter_mut().for_each(Vec::clear);
    }
}
