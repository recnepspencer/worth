//! Range summaries and summary-pruned visits. Both decide from a child's
//! cached key and summary before loading it, so only the nodes they enter
//! are loaded.

use std::ops::{Bound, RangeBounds};

use crate::node::{Body, Link};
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
    pub fn range_summary<R: RangeBounds<K>>(&self, range: R) -> Result<S, N::Error> {
        match &self.root {
            Some(root) if !inverted(&range) => summarize(&range, &root.link, false, &self.store),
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
        Body::Leaf(entries) => Ok(entries
            .iter()
            .filter(|(key, _)| range.contains(key))
            .fold(S::empty(), |summary, (key, value)| {
                summary.combine(&S::entry(key, value))
            })),
        Body::Branch(children) => {
            let mut summary = S::empty();
            for (at, child) in children.iter().enumerate() {
                if after_end(child.first(), range.end_bound()) {
                    break;
                }
                let next = children.get(at + 1).map(|next| next.first());
                if next.is_some_and(|next| before_start(next, range.start_bound())) {
                    continue;
                }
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
