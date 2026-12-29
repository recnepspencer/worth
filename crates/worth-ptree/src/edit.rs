//! Edits: one sorted batch applied in a single descent that copies each node
//! it touches once, loading the cold ones, then rebalanced with the verified
//! chunk plan.

use std::cmp::Ordering;
use std::mem;
use std::sync::Arc;

use crate::kernel::{height_ceiling, MIN_WIDTH};
use crate::node::{Body, Link, Node};
use crate::rebalance::{rebalance, settle_root};
use crate::store::NodeStore;
use crate::summary::Summary;
use crate::tree::PTree;

/// One change to a tree.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Edit<K, V> {
    Put(K, V),
    Remove(K),
}

type Change<K, V> = (K, Option<V>);

impl<K, V, S, N> PTree<K, V, S, N>
where
    K: Ord + Clone,
    V: Clone,
    S: Summary<K, V>,
    N: NodeStore<K, V, S> + Clone,
{
    pub fn insert(&self, key: K, value: V) -> Result<Self, N::Error> {
        self.edit_batch([Edit::Put(key, value)])
    }

    pub fn remove(&self, key: &K) -> Result<Self, N::Error> {
        self.edit_batch([Edit::Remove(key.clone())])
    }

    /// The tree with every edit applied as one batch. When two edits name
    /// one key, the later one wins. Each node on a touched path is loaded if
    /// cold and copied once; untouched subtrees stay shared, cold ones
    /// unloaded. A load failure leaves `self` as it was.
    pub fn edit_batch(
        &self,
        edits: impl IntoIterator<Item = Edit<K, V>>,
    ) -> Result<Self, N::Error> {
        self.clone().edit_owned(edits)
    }

    /// Apply a batch to a private transaction root. Paths shared with the
    /// opening snapshot or a speculative fork copy on first write. Later
    /// batches reuse them until the next fork. A failed load consumes the
    /// draft, leaving all snapshots intact.
    pub fn edit_owned(
        mut self,
        edits: impl IntoIterator<Item = Edit<K, V>>,
    ) -> Result<Self, N::Error> {
        let changes = latest_changes(edits);
        if changes.is_empty() {
            return Ok(self);
        }
        let mut root = match &self.root {
            Some(root) => root.link().shared(self.store())?,
            None => Arc::new(Node::new(Body::Leaf(Vec::new()))),
        };
        // Retain the protected reader before releasing the old root.
        if let Some(reader) = self.root.as_ref().and_then(crate::tree::Root::protected) {
            self.store = reader.clone();
        }
        self.root = None;
        let height = apply(&mut root, changes, &self.store)?;
        let (root, height) = settle_root(root, height);
        let edited = Self {
            root: root.map(Into::into),
            store: self.store,
        };
        edited.assert_shape(height);
        Ok(edited)
    }

    /// The verified height ceiling and the fill bound hold for a tree of
    /// this length `height` levels high.
    fn assert_shape(&self, height: usize) {
        let len = self.len();
        debug_assert!(
            usize::try_from(height_ceiling(worth_id::usize_to_u64(len)))
                .is_ok_and(|ceiling| height <= ceiling),
            "a tree of {len} entries is {height} levels high"
        );
        // A root branch holds two full subtrees: 2 * MIN_WIDTH^(height - 1).
        let least = (1..height).fold(2usize, |least, _| least.saturating_mul(MIN_WIDTH));
        debug_assert!(
            height <= 1 || len >= least,
            "a tree {height} levels high holds {len} entries, fewer than its fill bound {least}"
        );
    }
}

/// The edits sorted by key, keeping the last edit of each key.
fn latest_changes<K: Ord, V>(edits: impl IntoIterator<Item = Edit<K, V>>) -> Vec<Change<K, V>> {
    let mut changes: Vec<Change<K, V>> = edits
        .into_iter()
        .map(|edit| match edit {
            Edit::Put(key, value) => (key, Some(value)),
            Edit::Remove(key) => (key, None),
        })
        .collect();
    changes.sort_by(|left, right| left.0.cmp(&right.0));
    // The sort is stable. dedup_by removes its first argument, so move
    // the later edit into the retained slot, including its key.
    changes.dedup_by(|later, earlier| {
        if later.0 != earlier.0 {
            return false;
        }
        mem::swap(later, earlier);
        true
    });
    changes
}

/// Applies sorted, distinct `changes` below `node`, copying it first unless
/// this batch already owns it. Returns the levels from `node` down to its
/// leaves, which rebalancing a level never changes.
fn apply<K, V, S, N>(
    node: &mut Arc<Node<K, V, S, N::Handle>>,
    changes: Vec<Change<K, V>>,
    store: &N,
) -> Result<usize, N::Error>
where
    K: Ord + Clone,
    V: Clone,
    S: Summary<K, V>,
    N: NodeStore<K, V, S>,
{
    let node = Arc::make_mut(node);
    let mut height = 1;
    match &mut node.body {
        Body::Leaf(entries) => *entries = merged(mem::take(entries), changes),
        Body::Branch(children) => {
            let mut rest = changes;
            for (at, child) in children.iter_mut().enumerate().rev() {
                let split = match at {
                    0 => 0,
                    _ => rest.partition_point(|(key, _)| key < child.first()),
                };
                // A sorted run often belongs entirely to one subtree.
                // Hand down the buffer instead of copying it at every level.
                let part = if split == 0 {
                    mem::take(&mut rest)
                } else {
                    rest.split_off(split)
                };
                if part.is_empty() {
                    continue;
                }
                if let Link::Cold(handle) = &child.link {
                    child.link = Link::Resident(store.load(handle)?);
                }
                if let Link::Resident(below) = &mut child.link {
                    height = 1 + apply(below, part, store)?;
                }
                child.refresh();
                if rest.is_empty() {
                    break;
                }
            }
            rebalance(children, store)?;
            children.shrink_to_fit();
        }
    }
    node.refresh();
    Ok(height)
}

/// A sorted leaf with sorted, distinct changes applied.
fn merged<K: Ord, V>(mut entries: Vec<(K, V)>, mut changes: Vec<Change<K, V>>) -> Vec<(K, V)> {
    // A single accepted stage usually moves one posting or replaces one
    // value. Reuse the owned leaf buffer as well as its node.
    if changes.len() == 1
        && let Some((key, value)) = changes.pop()
    {
        let at = entries.binary_search_by(|(k, _)| k.cmp(&key));
        match (at, value) {
            (Ok(i), Some(value)) => {
                if let Some(entry) = entries.get_mut(i) {
                    *entry = (key, value);
                }
            }
            (Ok(i), None) => {
                entries.remove(i);
                entries.shrink_to_fit();
            }
            (Err(i), Some(value)) => {
                // A fresh or copied leaf can stay resident with just this posting.
                // Reuse spare capacity without growing the buffer geometrically.
                entries.reserve_exact(1);
                entries.insert(i, (key, value));
            }
            (Err(_), None) => {}
        }
        return entries;
    }
    let mut out = Vec::with_capacity(entries.len() + changes.len());
    let mut entries = entries.into_iter().peekable();
    for (key, value) in changes {
        while let Some(entry) = entries.next_if(|(existing, _)| *existing < key) {
            out.push(entry);
        }
        if entries
            .peek()
            .is_some_and(|(existing, _)| existing.cmp(&key) == Ordering::Equal)
        {
            entries.next();
        }
        if let Some(value) = value {
            out.push((key, value));
        }
    }
    out.extend(entries);
    // Replacements and removals consume no extra slots. This leaf may
    // remain reachable from historical roots long after the batch ends.
    out.shrink_to_fit();
    out
}
