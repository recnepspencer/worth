//! Restoring the fill bounds after an edit: joining underfull nodes with a
//! neighbour, cutting overfull ones with the verified chunk plan, and
//! settling the root.

use std::mem;
use std::sync::Arc;

use crate::kernel::{chunk_count, chunk_width, MAX_WIDTH, MIN_WIDTH};
use crate::node::{Body, Child, Link, Node};
use crate::store::NodeStore;
use crate::summary::Summary;

/// Restores the fill bounds of one level of children after their edits: an
/// empty child goes, an overfull one is cut in even chunks, and an underfull
/// one joins its later neighbour (or, last, its earlier one) and the pair is
/// cut again. Only a level with a single child may stay underfull; its
/// parent is then underfull and is rebalanced one level up. A cold child was
/// persisted within bounds and is loaded only to join an underfull neighbour.
pub(crate) fn rebalance<K, V, S, N>(
    children: &mut Vec<Child<K, V, S, N::Handle>>,
    store: &N,
) -> Result<(), N::Error>
where
    K: Clone,
    V: Clone,
    S: Summary<K, V>,
    N: NodeStore<K, V, S>,
{
    if children.iter().all(fits) {
        return Ok(());
    }
    let mut pending: Option<Body<K, V, S, N::Handle>> = None;
    let mut previous = Vec::new();
    for child in mem::take(children) {
        if child.is_empty() {
            continue;
        }
        if pending.is_none() && fits(&child) {
            children.push(child);
            continue;
        }
        if S::REUSE_RUNS {
            previous.push(child.summary().clone());
        }
        let mut body = contents(child.link, store)?;
        if let Some(earlier) = pending.take() {
            body = refilled(earlier.append(body), store)?;
        }
        if body.len() < MIN_WIDTH {
            pending = Some(body);
        } else {
            emit(children, body, &previous);
            previous.clear();
        }
    }
    if let Some(rest) = pending {
        let body = match children.pop() {
            Some(last) => {
                if S::REUSE_RUNS {
                    previous.push(last.summary().clone());
                }
                refilled(contents(last.link, store)?.append(rest), store)?
            }
            None => rest,
        };
        emit(children, body, &previous);
    }
    debug_assert!(
        children.len() <= 1 || children.iter().all(fits),
        "every child of a level with siblings is within the fill bounds"
    );
    Ok(())
}

/// Whether a child is within the fill bounds.
fn fits<K, V, S, H>(child: &Child<K, V, S, H>) -> bool {
    match &child.link {
        Link::Resident(node) => (MIN_WIDTH..=MAX_WIDTH).contains(&node.width()),
        Link::Cold(_) => true,
    }
}

/// A body joined from neighbours, with its own children rebalanced: each
/// neighbour may bring one underfull child, and joining them must not bury
/// those under a full level.
fn refilled<K, V, S, N>(
    body: Body<K, V, S, N::Handle>,
    store: &N,
) -> Result<Body<K, V, S, N::Handle>, N::Error>
where
    K: Clone,
    V: Clone,
    S: Summary<K, V>,
    N: NodeStore<K, V, S>,
{
    match body {
        Body::Branch(mut grandchildren) => {
            rebalance(&mut grandchildren, store)?;
            Ok(Body::Branch(grandchildren))
        }
        leaf => Ok(leaf),
    }
}

/// Cuts `body` into the verified chunk plan and appends the new nodes.
fn emit<K: Clone, V, S: Summary<K, V>, H>(
    children: &mut Vec<Child<K, V, S, H>>,
    body: Body<K, V, S, H>,
    previous: &[S],
) {
    let total = body.len();
    if total == 0 {
        return;
    }
    let chunks = chunk_count(total);
    match body {
        Body::Leaf(entries) => {
            let mut entries = entries.into_iter();
            for at in 0..chunks {
                let part = entries.by_ref().take(chunk_width(total, chunks, at));
                push_node(children, Body::Leaf(part.collect()), previous);
            }
        }
        Body::Branch(grandchildren) => {
            let mut grandchildren = grandchildren.into_iter();
            for at in 0..chunks {
                let part = grandchildren.by_ref().take(chunk_width(total, chunks, at));
                push_node(children, Body::Branch(part.collect()), previous);
            }
        }
    }
}

fn push_node<K: Clone, V, S: Summary<K, V>, H>(
    children: &mut Vec<Child<K, V, S, H>>,
    body: Body<K, V, S, H>,
    previous: &[S],
) {
    // The verified chunk plan gives every chunk at least one item, so a
    // chunk always yields a child.
    if let Some(child) = Child::resident(Arc::new(Node::rebuilt(body, previous))) {
        children.push(child);
    }
}

/// The body behind `link`: taken if nothing else shares it, copied if
/// something does, loaded and copied if it is cold.
fn contents<K, V, S, N>(
    link: Link<K, V, S, N::Handle>,
    store: &N,
) -> Result<Body<K, V, S, N::Handle>, N::Error>
where
    K: Clone,
    V: Clone,
    S: Clone,
    N: NodeStore<K, V, S>,
{
    let node = match link {
        Link::Resident(node) => node,
        Link::Cold(handle) => store.load(&handle)?,
    };
    Ok(match Arc::try_unwrap(node) {
        Ok(node) => node.body,
        Err(shared) => shared.body.clone(),
    })
}

/// Grows an overfull root by a level, and drops an empty root or a branch
/// root with a single child, until the root is within bounds. A cold child
/// that becomes the root was persisted within bounds and stays unloaded.
/// Returns the settled root with its height, given the height of `root`.
pub(crate) fn settle_root<K, V, S, H>(
    mut root: Arc<Node<K, V, S, H>>,
    mut height: usize,
) -> (Option<Child<K, V, S, H>>, usize)
where
    K: Clone,
    V: Clone,
    S: Summary<K, V>,
    H: Clone,
{
    loop {
        if root.is_empty() {
            return (None, 0);
        }
        if root.width() > MAX_WIDTH {
            let previous = S::REUSE_RUNS.then(|| root.summary().clone());
            let body = match Arc::try_unwrap(root) {
                Ok(node) => node.body,
                Err(shared) => shared.body.clone(),
            };
            let mut children = Vec::new();
            emit(&mut children, body, previous.as_slice());
            root = Arc::new(Node::new(Body::Branch(children)));
            height += 1;
            continue;
        }
        let single = match &root.body {
            Body::Branch(children) => match children.as_slice() {
                [only] => Some(only.clone()),
                _ => None,
            },
            Body::Leaf(_) => None,
        };
        let Some(only) = single else {
            return (Child::resident(root), height);
        };
        height -= 1;
        match only.link {
            Link::Resident(node) => root = node,
            Link::Cold(_) => return (Some(only), height),
        }
    }
}
