//! Borrow resident windows and hold a single path for cold point reads.
use crate::node::{Body, Link, Node};
use crate::store::NodeStore;
use crate::tree::{PTree, ReadLink};
use std::borrow::Cow;
use std::ops::{Range, RangeInclusive};
use std::sync::Arc;

/// Nearby probes of one immutable tree. A resident leaf can answer a
/// whole probe between its first and last keys. Point lookups may also
/// hold one fetched leaf and its ancestors for the duration of the walk.
pub struct RangeCursor<'a, K, V, S, N: NodeStore<K, V, S>> {
    store: &'a N,
    root: Option<ReadLink<'a, Link<K, V, S, N::Handle>>>,
    leaf: Option<Cow<'a, Arc<Node<K, V, S, N::Handle>>>>,
    path: Vec<(Arc<Node<K, V, S, N::Handle>>, usize)>,
    next: usize,
}

impl<K, V, S, N: NodeStore<K, V, S>> PTree<K, V, S, N> {
    pub fn range_cursor(&self) -> RangeCursor<'_, K, V, S, N> {
        RangeCursor {
            store: &self.store,
            root: self.root.as_ref().map(|root| root.link()),
            leaf: None,
            path: Vec::new(),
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

    fn load_leaf(&mut self, key: &K) -> Result<Option<Arc<Node<K, V, S, N::Handle>>>, N::Error> {
        let Some(root) = &self.root else {
            return Ok(None);
        };
        // A branch's last child has no local upper bound. Check from
        // the root down, discarding everything below the first turn.
        if let Some(turn) = self
            .path
            .iter()
            .position(|(node, at)| node.child_index(key) != Some(*at))
        {
            self.path.truncate(turn + 1);
        }
        let mut node = match self.path.pop() {
            Some((branch, _)) => branch,
            None => root.shared(self.store)?,
        };
        while let Body::Branch(children) = &node.body {
            let Some(at) = node.child_index(key) else {
                return Ok(None);
            };
            let Some(child) = children.get(at) else {
                return Ok(None);
            };
            let next = child.link.shared(self.store)?;
            self.path.push((node, at));
            node = next;
        }
        Ok(Some(node))
    }

    fn seek(&mut self, low: &K) -> Option<()> {
        let leaf = match self.root.as_ref()? {
            ReadLink::Borrowed(link) => Cow::Borrowed(resident_leaf(link, low)?),
            ReadLink::Pinned(link) => Cow::Owned(resident_leaf(link, low)?.clone()),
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
        let ReadLink::Borrowed(_) = self.root.as_ref()? else {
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
