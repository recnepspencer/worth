//! Range summaries and visits prune children before loading them.

use std::borrow::Cow;
use std::ops::{Bound, Range, RangeBounds, RangeInclusive};
use std::sync::Arc;

use crate::node::{Body, Child, Link, Node};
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
fn matching<'a, K: Ord, V>(
    entries: &'a [(K, V)],
    range: &'a impl RangeBounds<K>,
) -> impl DoubleEndedIterator<Item = &'a (K, V)> {
    let first = entries.partition_point(|(key, _)| !from_start(key, range.start_bound()));
    let end = range.end_bound();
    let last = entries.partition_point(|(key, _)| !after_end(key, end));
    entries.get(first..last).unwrap_or_default().iter()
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
        Body::Leaf(entries) => Ok(matching(entries, range)
            .fold(S::empty(), |summary, (key, value)| {
                summary.combine(&S::entry(key, value))
            })),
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
                let mut entries = matching(entries, self.range);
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

/// Nearby probes of one immutable tree. A resident leaf can answer a
/// whole probe between its first and last keys. Point lookups may also
/// hold one fetched leaf for the duration of the walk.
pub struct RangeCursor<'a, K, V, S, N: NodeStore<K, V, S>> {
    store: &'a N,
    root: Option<Cow<'a, Link<K, V, S, N::Handle>>>,
    leaf: Option<Cow<'a, Arc<Node<K, V, S, N::Handle>>>>,
    next: usize,
}

impl<K, V, S, N: NodeStore<K, V, S>> PTree<K, V, S, N> {
    pub fn range_cursor(&self) -> RangeCursor<'_, K, V, S, N> {
        RangeCursor {
            store: &self.store,
            root: self.root.as_ref().map(|root| root.link()),
            leaf: None,
            next: 0,
        }
    }
}

impl<'a, K: Ord, V, S, N: NodeStore<K, V, S>> RangeCursor<'a, K, V, S, N> {
    /// Return the matching entries only when both ends of the probe
    /// are known to be in this leaf. A gap between adjacent entries is
    /// enough to prove an empty result.
    fn local(&mut self, low: &K, high: &K) -> Option<Range<usize>> {
        let Body::Leaf(entries) = &self.leaf.as_ref()?.body else {
            return None;
        };
        let mut first = self.next;
        if first == 0 || entries.get(first - 1)?.0 >= *low || entries.get(first)?.0 < *low {
            if entries.first()?.0 > *low {
                return None;
            }
            first = entries.partition_point(|(key, _)| key < low);
        }
        let mut end = first;
        while let Some((key, _)) = entries.get(end) {
            if key > high {
                break;
            }
            end += 1;
        }
        if end == entries.len() && entries.last()?.0 < *high {
            return None;
        }
        self.next = end;
        Some(first..end)
    }

    /// Probe nearby keys in one immutable snapshot. Release the previous
    /// leaf on a miss and propagate every error from the next descent.
    pub fn get(&mut self, key: &K) -> Result<Option<&V>, N::Error> {
        if !self.covers(key) && self.seek(key).is_none() {
            self.leaf = None;
            self.leaf = self.load_leaf(key)?.map(Cow::Owned);
            self.next = 0;
        }
        let Some(Body::Leaf(entries)) = self.leaf.as_ref().map(|node| &node.body) else {
            return Ok(None);
        };
        if entries.get(self.next).is_none_or(|(k, _)| k != key) {
            self.next = entries.partition_point(|(k, _)| k < key);
        }
        let found = entries.get(self.next).filter(|(k, _)| k == key);
        self.next += usize::from(found.is_some());
        Ok(found.map(|(_, v)| v))
    }

    fn covers(&self, key: &K) -> bool {
        self.leaf.as_ref().is_some_and(|node| match &node.body {
            Body::Leaf(entries) => {
                entries.get(self.next).is_some_and(|(k, _)| k == key)
                    || (entries.first().is_some_and(|(k, _)| k <= key)
                        && entries.last().is_some_and(|(k, _)| k >= key))
            }
            Body::Branch(_) => false,
        })
    }

    fn load_leaf(&self, key: &K) -> Result<Option<Arc<Node<K, V, S, N::Handle>>>, N::Error> {
        let Some(root) = &self.root else {
            return Ok(None);
        };
        let mut node = root.shared(self.store)?;
        while let Body::Branch(_) = &node.body {
            let Some(child) = node.covering_link(key) else {
                return Ok(None);
            };
            node = child.shared(self.store)?;
        }
        Ok(Some(node))
    }

    fn seek(&mut self, low: &K) -> Option<()> {
        let leaf = match self.root.as_ref()? {
            Cow::Borrowed(link) => Cow::Borrowed(resident_leaf(link, low)?),
            Cow::Owned(link) => Cow::Owned(resident_leaf(link, low)?.clone()),
        };
        self.leaf = Some(leaf);
        self.next = 0;
        Some(())
    }

    /// Borrow from the tree for a reader that outlives this cursor.
    /// Only a fixed resident root can lend its leaf for that long.
    pub fn resident(&mut self, range: &RangeInclusive<K>) -> Option<&'a [(K, V)]> {
        if range.is_empty() {
            return Some(&[]);
        }
        let Cow::Borrowed(_) = self.root.as_ref()? else {
            return None;
        };
        let found = self.interval(range)?;
        let Cow::Borrowed(node) = self.leaf.as_ref()? else {
            return None;
        };
        match &node.body {
            Body::Leaf(entries) => entries.get(found),
            Body::Branch(_) => None,
        }
    }

    /// Borrow for the current probe only. The cursor can also lend a
    /// shared root's leaf while a checkpoint releases the original.
    /// Neither kind of borrow loads a page on a miss.
    pub fn window(&mut self, range: &RangeInclusive<K>) -> Option<&[(K, V)]> {
        if range.is_empty() {
            return Some(&[]);
        }
        let found = self.interval(range)?;
        match &self.leaf.as_ref()?.body {
            Body::Leaf(entries) => entries.get(found),
            Body::Branch(_) => None,
        }
    }

    fn interval(&mut self, range: &RangeInclusive<K>) -> Option<Range<usize>> {
        let (low, high) = (range.start(), range.end());
        self.local(low, high).or_else(|| {
            self.seek(low)?;
            self.local(low, high)
        })
    }
}

fn resident_leaf<'a, K: Ord, V, S, H>(
    mut link: &'a Link<K, V, S, H>,
    low: &K,
) -> Option<&'a Arc<Node<K, V, S, H>>> {
    while let Link::Resident(node) = link {
        if matches!(node.body, Body::Leaf(_)) {
            return Some(node);
        }
        link = node.covering_link(low)?;
    }
    None
}
