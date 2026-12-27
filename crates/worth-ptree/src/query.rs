//! Range summaries and visits prune children before loading them.

mod cursor;
pub use cursor::RangeCursor;
use std::ops::{Bound, RangeBounds};

use crate::node::{Body, Child, Link};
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
    /// Summarize `range` in O(log N), loading only the two boundary paths.
    pub fn range_summary<R: RangeBounds<K>>(&self, range: R) -> Result<S, N::Error> {
        match &self.root {
            Some(root) if !inverted(&range) => summarize(&range, &root.link(), false, &self.store),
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
            each: &mut |k: &K, v: &V| {
                each(k, v);
                true
            },
            reverse: false,
            entered: 0,
        };
        visit.walk(&root.link(), &self.store)?;
        Ok(visit.entered)
    }

    /// Walk from either edge, loading no further subtrees once the visitor returns false.
    pub fn visit_while<R: RangeBounds<K>>(
        &self,
        range: R,
        reverse: bool,
        mut each: impl FnMut(&K, &V) -> bool,
    ) -> Result<(), N::Error> {
        if inverted(&range) {
            return Ok(());
        }
        if let Some(root) = &self.root {
            Visit {
                range: &range,
                enter: &mut |_: &S| true,
                each: &mut each,
                reverse,
                entered: 0,
            }
            .walk(&root.link(), &self.store)?;
        }
        Ok(())
    }
}

/// Whether `range` holds no key at all because its bounds cross.
fn inverted<K: Ord, R: RangeBounds<K>>(range: &R) -> bool {
    match (range.start_bound(), range.end_bound()) {
        (Bound::Included(low), Bound::Included(high)) => low > high,
        (Bound::Included(low) | Bound::Excluded(low), Bound::Excluded(high))
        | (Bound::Excluded(low), Bound::Included(high)) => low >= high,
        (Bound::Unbounded, _) | (_, Bound::Unbounded) => false,
    }
}

/// Whether every key at or after `first` lies at or after `start`.
fn from_start<K: Ord>(first: &K, start: Bound<&K>) -> bool {
    match start {
        Bound::Included(start) => first >= start,
        Bound::Excluded(start) => first > start,
        Bound::Unbounded => true,
    }
}

/// Whether every key before `next` lies within `end`.
fn before_end<K: Ord>(next: &K, end: Bound<&K>) -> bool {
    match end {
        Bound::Included(end) | Bound::Excluded(end) => next <= end,
        Bound::Unbounded => true,
    }
}

/// Skip entire children whose successor starts at or before the lower
/// bound. Keep the covering child even for an excluded bound: the child
/// can still hold keys above it.
fn overlapping<'a, K: Ord, V, S, H>(
    children: &'a [Child<K, V, S, H>],
    start: Bound<&K>,
) -> &'a [Child<K, V, S, H>] {
    let after = children.partition_point(|child| before_start(child.first(), start));
    children.get(after.saturating_sub(1)..).unwrap_or_default()
}

/// A narrow probe need only examine the matching part of a sorted leaf.
fn matching<'a, K: Ord, V>(entries: &'a [(K, V)], range: &'a impl RangeBounds<K>) -> &'a [(K, V)] {
    let first = entries.partition_point(|(key, _)| !from_start(key, range.start_bound()));
    let end = range.end_bound();
    let last = entries.partition_point(|(key, _)| !after_end(key, end));
    entries.get(first..last).unwrap_or_default()
}

/// The summary of `range` below `link`; `high_inside`: every key below
/// `link` lies within the range's end.
fn summarize<K, V, S, N, R>(
    range: &R,
    link: &Link<K, V, S, N::Handle>,
    high_inside: bool,
    store: &N,
) -> Result<S, N::Error>
where
    K: Ord,
    S: Summary<K, V>,
    N: NodeStore<K, V, S>,
    R: RangeBounds<K>,
{
    let node = link.fetch(store)?;
    match &node.body {
        Body::Leaf(entries) => Ok(S::leaf(matching(entries, range))),
        Body::Branch(children) => {
            let children = overlapping(children, range.start_bound());
            let mut summary = S::empty();
            for (at, child) in children.iter().enumerate() {
                if after_end(child.first(), range.end_bound()) {
                    break;
                }
                let next = children.get(at + 1).map(|next| next.first());
                let inside_high =
                    next.map_or(high_inside, |next| before_end(next, range.end_bound()));
                let part = if from_start(child.first(), range.start_bound()) && inside_high {
                    child.summary().clone()
                } else {
                    summarize(range, &child.link, inside_high, store)?
                };
                summary = summary.combine(&part);
            }
            Ok(summary)
        }
    }
}

/// One summary-pruned walk over a key range.
struct Visit<'a, R, E, F> {
    range: &'a R,
    enter: &'a mut E,
    each: &'a mut F,
    reverse: bool,
    entered: usize,
}

impl<R, E, F> Visit<'_, R, E, F> {
    /// Walks the node behind `link`, whose summary `enter` already accepted.
    fn walk<K, V, S, N>(
        &mut self,
        link: &Link<K, V, S, N::Handle>,
        store: &N,
    ) -> Result<bool, N::Error>
    where
        K: Ord,
        R: RangeBounds<K>,
        E: FnMut(&S) -> bool,
        F: FnMut(&K, &V) -> bool,
        N: NodeStore<K, V, S>,
    {
        let node = link.fetch(store)?;
        self.entered += 1;
        match &node.body {
            Body::Leaf(entries) => {
                let mut entries = matching(entries, self.range).iter();
                let each = |(k, v): &(K, V)| (self.each)(k, v);
                Ok(if self.reverse {
                    entries.rev().all(each)
                } else {
                    entries.all(each)
                })
            }
            Body::Branch(children) => {
                let children = overlapping(children, self.range.start_bound());
                let end =
                    children.partition_point(|c| !after_end(c.first(), self.range.end_bound()));
                let mut children = children.iter().take(end);
                while let Some(child) = if self.reverse {
                    children.next_back()
                } else {
                    children.next()
                } {
                    if (self.enter)(child.summary()) && !self.walk(&child.link, store)? {
                        return Ok(false);
                    }
                }
                Ok(true)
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
