//! Range summaries and summary-pruned visits.

use std::ops::{Bound, RangeBounds, RangeInclusive};

use crate::node::{Body, Node, NodeStore};
use crate::summary::Summary;
use crate::tree::PTree;

impl<K, V, S, N> PTree<K, V, S, N>
where
    K: Ord + Clone,
    V: Clone,
    S: Summary<K, V>,
    N: NodeStore<K, V, S>,
{
    /// The summary of the entries whose keys lie in `range`, in O(log N):
    /// every subtree wholly inside the range answers with its cached summary.
    pub fn range_summary(&self, range: RangeInclusive<&K>) -> S {
        let (low, high) = range.into_inner();
        match &self.root {
            Some(root) if low <= high => summarize(root, low, high, false),
            _ => S::empty(),
        }
    }

    /// Calls `each` for every entry in `range`, in key order, descending only
    /// into subtrees whose summary `enter` accepts. Returns how many nodes it
    /// entered, which is what the visit costs.
    pub fn visit<R: RangeBounds<K>>(
        &self,
        range: R,
        mut enter: impl FnMut(&S) -> bool,
        mut each: impl FnMut(&K, &V),
    ) -> usize {
        let mut entered = 0;
        if let Some(root) = &self.root {
            walk(root, &range, &mut enter, &mut each, &mut entered);
        }
        entered
    }
}

/// `high_inside`: every key below `node` is at most `high`.
fn summarize<K: Ord, V, S: Summary<K, V>>(
    node: &Node<K, V, S>,
    low: &K,
    high: &K,
    high_inside: bool,
) -> S {
    match &node.body {
        Body::Leaf(entries) => entries
            .iter()
            .filter(|(key, _)| low <= key && key <= high)
            .fold(S::empty(), |summary, (key, value)| {
                summary.combine(&S::entry(key, value))
            }),
        Body::Branch(children) => {
            let mut summary = S::empty();
            for (at, child) in children.iter().enumerate() {
                if child.first > *high {
                    break;
                }
                let next = children.get(at + 1).map(|next| &next.first);
                if next.is_some_and(|next| next <= low) {
                    continue;
                }
                let inside_high = next.map_or(high_inside, |next| next <= high);
                let part = if low <= &child.first && inside_high {
                    child.node.summary().clone()
                } else {
                    summarize(&child.node, low, high, inside_high)
                };
                summary = summary.combine(&part);
            }
            summary
        }
    }
}

fn walk<K, V, S, R>(
    node: &Node<K, V, S>,
    range: &R,
    enter: &mut impl FnMut(&S) -> bool,
    each: &mut impl FnMut(&K, &V),
    entered: &mut usize,
) where
    K: Ord,
    R: RangeBounds<K>,
{
    if !enter(node.summary()) {
        return;
    }
    *entered += 1;
    match &node.body {
        Body::Leaf(entries) => {
            for (key, value) in entries.iter().filter(|(key, _)| range.contains(key)) {
                each(key, value);
            }
        }
        Body::Branch(children) => {
            for (at, child) in children.iter().enumerate() {
                if after_end(&child.first, range.end_bound()) {
                    break;
                }
                let next = children.get(at + 1).map(|next| &next.first);
                if next.is_some_and(|next| before_start(next, range.start_bound())) {
                    continue;
                }
                walk(&child.node, range, enter, each, entered);
            }
        }
    }
}

/// Whether every key at or after `first` lies past `end`.
fn after_end<K: Ord>(first: &K, end: Bound<&K>) -> bool {
    match end {
        Bound::Included(end) => first > end,
        Bound::Excluded(end) => first >= end,
        Bound::Unbounded => false,
    }
}

/// Whether every key before `next` lies before `start`.
fn before_start<K: Ord>(next: &K, start: Bound<&K>) -> bool {
    match start {
        Bound::Included(start) | Bound::Excluded(start) => next <= start,
        Bound::Unbounded => false,
    }
}
