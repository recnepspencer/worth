//! Incremental edits: one root-to-leaf path rebuilt, `O(log P)` nodes
//! re-reduced, and none above the first whose aggregate kept its bytes.

use std::cmp::Ordering;
use std::sync::Arc;

use super::canonical::CanonicalBytes;
use super::node::{assemble, relink, same_aggregate, Entry, Link, Node};
use super::Reduce;
use crate::{Error, Work};

/// A rebuilt subtree, whether its aggregate kept its canonical bytes, and
/// the value the edit displaced.
pub(crate) struct Edited<K, V, A> {
    pub(crate) link: Link<K, V, A>,
    pub(crate) same: bool,
    pub(crate) previous: Option<V>,
}

/// What an edit does at the node holding its key, or where the key belongs.
pub(super) enum Edit<K, V> {
    /// Insert the entry, or replace the value of its key.
    Upsert(Entry<K, V>),
    /// Replace the value of an existing key; nothing if it is absent.
    Replace(Entry<K, V>),
    /// Remove a key; nothing if it is absent.
    Remove(K),
}

impl<K, V> Edit<K, V> {
    fn key(&self) -> &K {
        match self {
            Self::Upsert(entry) | Self::Replace(entry) => &entry.key,
            Self::Remove(key) => key,
        }
    }
}

/// Applies `edit` below `link`, or `None` when it changes nothing.
pub(super) fn apply<K, V, A>(
    work: &Work,
    link: &Link<K, V, A>,
    edit: Edit<K, V>,
) -> Result<Option<Edited<K, V, A>>, Error>
where
    K: Ord + Clone + CanonicalBytes,
    V: Clone,
    A: Reduce<V>,
{
    let Some(node) = link else {
        return match edit {
            Edit::Upsert(entry) => fresh(assemble(work, entry, None, None)?, None, None),
            Edit::Replace(_) | Edit::Remove(_) => Ok(None),
        };
    };
    let side = edit.key().cmp(&node.entry.key);
    match (side, edit) {
        (Ordering::Less | Ordering::Greater, Edit::Upsert(entry))
            if entry.outranks(&node.entry) =>
        {
            let (left, right) = split(work, link, &entry.key)?;
            fresh(assemble(work, entry, left, right)?, Some(node), None)
        }
        (Ordering::Equal, edit) => at_key(work, node, edit),
        (Ordering::Less, edit) => {
            let child = apply(work, &node.left, edit)?;
            child
                .map(|child| ascend(work, node, child, true))
                .transpose()
        }
        (Ordering::Greater, edit) => {
            let child = apply(work, &node.right, edit)?;
            child
                .map(|child| ascend(work, node, child, false))
                .transpose()
        }
    }
}

/// The edit at the node holding its key.
fn at_key<K, V, A>(
    work: &Work,
    node: &Arc<Node<K, V, A>>,
    edit: Edit<K, V>,
) -> Result<Option<Edited<K, V, A>>, Error>
where
    K: Ord + Clone + CanonicalBytes,
    V: Clone,
    A: Reduce<V>,
{
    let previous = Some(node.entry.value.clone());
    let (left, right) = (node.left.clone(), node.right.clone());
    match edit {
        Edit::Upsert(entry) | Edit::Replace(entry) => {
            fresh(assemble(work, entry, left, right)?, Some(node), previous)
        }
        Edit::Remove(_) => {
            let merged = merge(work, &left, &right)?;
            let same = same_aggregate(Some(&node.aggregate), &merged);
            Ok(Some(Edited {
                link: merged,
                same,
                previous,
            }))
        }
    }
}

/// A subtree rebuilt in place of `old`, compared with it byte for byte.
fn fresh<K, V, A: CanonicalBytes>(
    rebuilt: Arc<Node<K, V, A>>,
    old: Option<&Arc<Node<K, V, A>>>,
    previous: Option<V>,
) -> Result<Option<Edited<K, V, A>>, Error> {
    let link = Some(rebuilt);
    let same = same_aggregate(old.map(|old| &old.aggregate), &link);
    Ok(Some(Edited {
        link,
        same,
        previous,
    }))
}

/// `node` over its edited child: relinked without work when the child's
/// aggregate kept its bytes, re-reduced and compared otherwise.
fn ascend<K, V, A>(
    work: &Work,
    node: &Node<K, V, A>,
    child: Edited<K, V, A>,
    on_left: bool,
) -> Result<Edited<K, V, A>, Error>
where
    K: Clone,
    V: Clone,
    A: Reduce<V>,
{
    let (left, right) = if on_left {
        (child.link, node.right.clone())
    } else {
        (node.left.clone(), child.link)
    };
    if child.same {
        let link = Some(relink(node, left, right));
        return Ok(Edited { link, ..child });
    }
    let link = Some(assemble(work, node.entry.clone(), left, right)?);
    let same = same_aggregate(Some(&node.aggregate), &link);
    Ok(Edited {
        link,
        same,
        previous: child.previous,
    })
}

/// The keys of `link` below `key` and above it; `key` itself is absent.
fn split<K, V, A>(
    work: &Work,
    link: &Link<K, V, A>,
    key: &K,
) -> Result<(Link<K, V, A>, Link<K, V, A>), Error>
where
    K: Ord + Clone,
    V: Clone,
    A: Reduce<V>,
{
    let Some(node) = link else {
        return Ok((None, None));
    };
    if *key < node.entry.key {
        let (below, above) = split(work, &node.left, key)?;
        let above = assemble(work, node.entry.clone(), above, node.right.clone())?;
        Ok((below, Some(above)))
    } else {
        let (below, above) = split(work, &node.right, key)?;
        let below = assemble(work, node.entry.clone(), node.left.clone(), below)?;
        Ok((Some(below), above))
    }
}

/// One treap of every key of `left` then every key of `right`.
fn merge<K, V, A>(
    work: &Work,
    left: &Link<K, V, A>,
    right: &Link<K, V, A>,
) -> Result<Link<K, V, A>, Error>
where
    K: Ord + Clone,
    V: Clone,
    A: Reduce<V>,
{
    let (low, high) = match (left, right) {
        (None, other) | (other, None) => return Ok(other.clone()),
        (Some(low), Some(high)) => (low, high),
    };
    let node = if low.entry.outranks(&high.entry) {
        let merged = merge(work, &low.right, right)?;
        assemble(work, low.entry.clone(), low.left.clone(), merged)?
    } else {
        let merged = merge(work, left, &high.left)?;
        assemble(work, high.entry.clone(), merged, high.right.clone())?
    };
    Ok(Some(node))
}
