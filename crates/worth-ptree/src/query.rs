//! Range summaries and summary-pruned visits. Both decide from a child's
//! cached key and summary before loading it, so only the nodes they enter
//! are loaded.

use std::ops::{Bound, RangeBounds, RangeInclusive};

use crate::child::Link;
use crate::node::Body;
use crate::store::NodeStore;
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
    /// every subtree wholly inside the range answers with its cached summary,
    /// so only the two boundary paths are loaded.
    pub fn range_summary(&self, range: RangeInclusive<&K>) -> Result<S, N::Error> {
        let (low, high) = range.into_inner();
        match &self.root {
            Some(root) if low <= high => {
                let bounds = Span { low, high };
                bounds.summarize(&root.link, false, &self.store)
            }
            _ => Ok(S::empty()),
        }
    }

    /// Calls `each` for every entry in `range`, in key order, entering only
    /// subtrees whose cached summary `enter` accepts. Returns how many nodes
    /// it entered, which is how many it loaded when the tree is cold.
    pub fn visit<R: RangeBounds<K>>(
        &self,
        range: R,
        mut enter: impl FnMut(&S) -> bool,
        mut each: impl FnMut(&K, &V),
    ) -> Result<usize, N::Error> {
        let Some(root) = &self.root else {
            return Ok(0);
        };
        if !enter(&root.summary) {
            return Ok(0);
        }
        let mut visit = Visit {
            range: &range,
            enter: &mut enter,
            each: &mut each,
            entered: 0,
        };
        visit.walk(&root.link, &self.store)?;
        Ok(visit.entered)
    }
}

/// The inclusive key range a summary is taken over.
struct Span<'a, K> {
    low: &'a K,
    high: &'a K,
}

impl<K: Ord> Span<'_, K> {
    /// `high_inside`: every key below `link` is at most `high`.
    fn summarize<V, S, N>(
        &self,
        link: &Link<K, V, S, N::Handle>,
        high_inside: bool,
        store: &N,
    ) -> Result<S, N::Error>
    where
        S: Summary<K, V>,
        N: NodeStore<K, V, S>,
    {
        let node = link.fetch(store)?;
        let (low, high) = (self.low, self.high);
        match &node.body {
            Body::Leaf(entries) => Ok(entries
                .iter()
                .filter(|(key, _)| low <= key && key <= high)
                .fold(S::empty(), |summary, (key, value)| {
                    summary.combine(&S::entry(key, value))
                })),
            Body::Branch(children) => {
                let mut summary = S::empty();
                for (at, child) in children.iter().enumerate() {
                    if child.first() > high {
                        break;
                    }
                    let next = children.get(at + 1).map(|next| next.first());
                    if next.is_some_and(|next| next <= low) {
                        continue;
                    }
                    let inside_high = next.map_or(high_inside, |next| next <= high);
                    let part = if low <= child.first() && inside_high {
                        child.summary().clone()
                    } else {
                        self.summarize(&child.link, inside_high, store)?
                    };
                    summary = summary.combine(&part);
                }
                Ok(summary)
            }
        }
    }
}

/// One summary-pruned walk over a key range.
struct Visit<'a, R, E, F> {
    range: &'a R,
    enter: &'a mut E,
    each: &'a mut F,
    entered: usize,
}

impl<R, E, F> Visit<'_, R, E, F> {
    /// Walks the node behind `link`, whose summary `enter` already accepted.
    fn walk<K, V, S, N>(
        &mut self,
        link: &Link<K, V, S, N::Handle>,
        store: &N,
    ) -> Result<(), N::Error>
    where
        K: Ord,
        R: RangeBounds<K>,
        E: FnMut(&S) -> bool,
        F: FnMut(&K, &V),
        N: NodeStore<K, V, S>,
    {
        let node = link.fetch(store)?;
        self.entered += 1;
        match &node.body {
            Body::Leaf(entries) => {
                for (key, value) in entries.iter().filter(|(key, _)| self.range.contains(key)) {
                    (self.each)(key, value);
                }
            }
            Body::Branch(children) => {
                for (at, child) in children.iter().enumerate() {
                    if after_end(child.first(), self.range.end_bound()) {
                        break;
                    }
                    let next = children.get(at + 1).map(|next| next.first());
                    if next.is_some_and(|next| before_start(next, self.range.start_bound())) {
                        continue;
                    }
                    if (self.enter)(child.summary()) {
                        self.walk(&child.link, store)?;
                    }
                }
            }
        }
        Ok(())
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
