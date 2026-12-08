//! Edits: one sorted batch applied in a single descent, copying only shared
//! nodes, then rebalanced with the verified chunk plan.

use std::cmp::Ordering;
use std::mem;
use std::sync::Arc;

use crate::kernel::{chunk_count, chunk_width, MAX_WIDTH, MIN_WIDTH};
use crate::node::{Body, Child, Node, NodeStore};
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
    N: NodeStore<K, V, S>,
{
    pub fn insert(&mut self, key: K, value: V) {
        self.edit_batch([Edit::Put(key, value)]);
    }

    pub fn remove(&mut self, key: &K) {
        self.edit_batch([Edit::Remove(key.clone())]);
    }

    /// Applies every edit as one transient batch. When two edits name one
    /// key, the later one wins. Each node the batch touches is copied at most
    /// once, and only if a snapshot still shares it.
    pub fn edit_batch(&mut self, edits: impl IntoIterator<Item = Edit<K, V>>) {
        let mut changes: Vec<Change<K, V>> = edits
            .into_iter()
            .map(|edit| match edit {
                Edit::Put(key, value) => (key, Some(value)),
                Edit::Remove(key) => (key, None),
            })
            .collect();
        if changes.is_empty() {
            return;
        }
        changes.sort_by(|left, right| left.0.cmp(&right.0));
        let mut latest: Vec<Change<K, V>> = Vec::with_capacity(changes.len());
        for change in changes {
            match latest.last_mut() {
                Some(last) if last.0 == change.0 => *last = change,
                _ => latest.push(change),
            }
        }
        let mut root = match self.root.take() {
            Some(root) => root,
            None => self.store.store(Node::new(Body::Leaf(Vec::new()))),
        };
        apply(&mut root, latest, &self.store);
        self.root = settle_root(root, &self.store);
        self.assert_shape();
    }
}

/// The node in `slot`, copied through `store` first if a snapshot shares it.
fn owned<'a, K, V, S, N>(slot: &'a mut Arc<Node<K, V, S>>, store: &N) -> &'a mut Node<K, V, S>
where
    K: Clone,
    V: Clone,
    S: Clone,
    N: NodeStore<K, V, S>,
{
    if Arc::get_mut(slot).is_none() {
        *slot = store.store((**slot).clone());
    }
    Arc::make_mut(slot)
}

fn apply<K, V, S, N>(slot: &mut Arc<Node<K, V, S>>, changes: Vec<Change<K, V>>, store: &N)
where
    K: Ord + Clone,
    V: Clone,
    S: Summary<K, V>,
    N: NodeStore<K, V, S>,
{
    let node = owned(slot, store);
    match &mut node.body {
        Body::Leaf(entries) => *entries = merged(mem::take(entries), changes),
        Body::Branch(children) => {
            let mut rest = changes;
            for at in (0..children.len()).rev() {
                let split = match at {
                    0 => 0,
                    _ => rest.partition_point(|(key, _)| *key < children[at].first),
                };
                let part = rest.split_off(split);
                if part.is_empty() {
                    continue;
                }
                let child = &mut children[at];
                apply(&mut child.node, part, store);
                if let Some(first) = child.node.first_key() {
                    child.first = first.clone();
                }
            }
            rebalance(children, store);
        }
    }
    node.refresh();
}

/// A sorted leaf with sorted, distinct changes applied.
fn merged<K: Ord, V>(entries: Vec<(K, V)>, changes: Vec<Change<K, V>>) -> Vec<(K, V)> {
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
    out
}

/// Restores the fill bounds of one level of children after their edits: an
/// empty child goes, an overfull one is cut in even chunks, and an underfull
/// one joins its later neighbour (or, last, its earlier one) and the pair is
/// cut again. Only a level with a single child may stay underfull; its
/// parent is then underfull and is rebalanced one level up.
fn rebalance<K, V, S, N>(children: &mut Vec<Child<K, V, S>>, store: &N)
where
    K: Clone,
    V: Clone,
    S: Summary<K, V>,
    N: NodeStore<K, V, S>,
{
    let fits = |child: &Child<K, V, S>| (MIN_WIDTH..=MAX_WIDTH).contains(&child.node.width());
    if children.iter().all(fits) {
        return;
    }
    let mut pending: Option<Body<K, V, S>> = None;
    for child in mem::take(children) {
        if child.node.width() == 0 {
            continue;
        }
        if pending.is_none() && fits(&child) {
            children.push(child);
            continue;
        }
        let mut body = contents(child.node);
        if let Some(earlier) = pending.take() {
            body = refilled(earlier.append(body), store);
        }
        if body.len() < MIN_WIDTH {
            pending = Some(body);
        } else {
            emit(children, body, store);
        }
    }
    if let Some(rest) = pending {
        let body = match children.pop() {
            Some(last) => refilled(contents(last.node).append(rest), store),
            None => rest,
        };
        emit(children, body, store);
    }
    debug_assert!(
        children.len() <= 1 || children.iter().all(fits),
        "every child of a level with siblings is within the fill bounds"
    );
}

/// A body joined from neighbours, with its own children rebalanced: each
/// neighbour may bring one underfull child, and joining them must not bury
/// those under a full level.
fn refilled<K, V, S, N>(body: Body<K, V, S>, store: &N) -> Body<K, V, S>
where
    K: Clone,
    V: Clone,
    S: Summary<K, V>,
    N: NodeStore<K, V, S>,
{
    match body {
        Body::Branch(mut grandchildren) => {
            rebalance(&mut grandchildren, store);
            Body::Branch(grandchildren)
        }
        leaf => leaf,
    }
}

/// Cuts `body` into the verified chunk plan and appends the new nodes.
pub(crate) fn emit<K, V, S, N>(children: &mut Vec<Child<K, V, S>>, body: Body<K, V, S>, store: &N)
where
    K: Clone,
    S: Summary<K, V>,
    N: NodeStore<K, V, S>,
{
    let total = body.len();
    if total == 0 {
        return;
    }
    let chunks = chunk_count(total);
    match body {
        Body::Leaf(entries) => {
            let mut entries = entries.into_iter();
            for at in 0..chunks {
                let part: Vec<_> = entries
                    .by_ref()
                    .take(chunk_width(total, chunks, at))
                    .collect();
                push_node(children, Body::Leaf(part), store);
            }
        }
        Body::Branch(grandchildren) => {
            let mut grandchildren = grandchildren.into_iter();
            for at in 0..chunks {
                let part: Vec<_> = grandchildren
                    .by_ref()
                    .take(chunk_width(total, chunks, at))
                    .collect();
                push_node(children, Body::Branch(part), store);
            }
        }
    }
}

fn push_node<K, V, S, N>(children: &mut Vec<Child<K, V, S>>, body: Body<K, V, S>, store: &N)
where
    K: Clone,
    S: Summary<K, V>,
    N: NodeStore<K, V, S>,
{
    let node = store.store(Node::new(body));
    let first = node
        .first_key()
        .expect("a chunk holds at least one item")
        .clone();
    children.push(Child { first, node });
}

/// The body of `node`, taken if nothing else shares it and copied otherwise.
pub(crate) fn contents<K: Clone, V: Clone, S: Clone>(node: Arc<Node<K, V, S>>) -> Body<K, V, S> {
    match Arc::try_unwrap(node) {
        Ok(node) => node.body,
        Err(shared) => shared.body.clone(),
    }
}

/// Grows an overfull root by a level, and drops an empty root or a branch
/// root with a single child, until the root is within bounds.
fn settle_root<K, V, S, N>(mut root: Arc<Node<K, V, S>>, store: &N) -> Option<Arc<Node<K, V, S>>>
where
    K: Clone,
    V: Clone,
    S: Summary<K, V>,
    N: NodeStore<K, V, S>,
{
    loop {
        if root.is_empty() {
            return None;
        }
        if root.width() > MAX_WIDTH {
            let mut children = Vec::new();
            emit(&mut children, contents(root), store);
            root = store.store(Node::new(Body::Branch(children)));
            continue;
        }
        match &root.body {
            Body::Branch(children) if children.len() == 1 => root = Arc::clone(&children[0].node),
            _ => return Some(root),
        }
    }
}
