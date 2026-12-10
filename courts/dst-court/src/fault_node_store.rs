//! An adversarial `worth_ptree::NodeStore`: every persisted node is kept as
//! a cold, re-validated copy; loads go through a tiny cache that evicts at
//! random; loads and persists fail at a seeded rate; and named pages can
//! be poisoned so every load of them fails. A tree can never rely on a
//! node staying resident, and every fault is replayable. Rate faults draw
//! from the store's generator in load order, so they are deterministic
//! only for a single-threaded caller; poisoned pages fail the same way
//! under any parallelism.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use worth_ptree::{Child, Link, Node, NodeBody, NodeStore, Summary};

use crate::rng::Rng;

/// A persisted node's handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PageId(usize);

/// Why the store refused an operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// A seeded fault.
    Injected,
    /// `persist` was handed a node with a resident child, which the
    /// `NodeStore` contract rules out.
    ResidentChild,
    /// A stored node no longer rebuilds through `Node::leaf`/`Node::branch`.
    Malformed,
    /// `load` was handed a page this store never persisted.
    UnknownPage,
}

struct State<K, V, S> {
    durable: Vec<Node<K, V, S, PageId>>,
    cache: BTreeMap<PageId, Arc<Node<K, V, S, PageId>>>,
    capacity: usize,
    fault_per_mille: u64,
    poisoned: BTreeSet<PageId>,
    rng: Rng,
    loads: u64,
    persists: u64,
}

/// Shared by every tree cloned from it, like a real page store.
pub struct FaultNodeStore<K, V, S>(Arc<Mutex<State<K, V, S>>>);

impl<K, V, S> Clone for FaultNodeStore<K, V, S> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<K, V, S> FaultNodeStore<K, V, S> {
    fn state(&self) -> MutexGuard<'_, State<K, V, S>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<K: Ord + Clone, V: Clone, S: Summary<K, V>> FaultNodeStore<K, V, S> {
    /// A store whose cache holds at most `capacity` loaded nodes and whose
    /// faults draw from `rng`.
    pub fn new(rng: Rng, capacity: usize) -> Self {
        Self(Arc::new(Mutex::new(State {
            durable: Vec::new(),
            cache: BTreeMap::new(),
            capacity,
            fault_per_mille: 0,
            poisoned: BTreeSet::new(),
            rng,
            loads: 0,
            persists: 0,
        })))
    }

    /// Fail each later load or persist with probability `per_mille / 1000`.
    pub fn set_faults(&self, per_mille: u64) {
        self.state().fault_per_mille = per_mille;
    }

    /// Runs `read` with faults off, restoring the rate afterwards.
    pub fn quiet<R>(&self, read: impl FnOnce() -> R) -> R {
        let rate = std::mem::replace(&mut self.state().fault_per_mille, 0);
        let out = read();
        self.state().fault_per_mille = rate;
        out
    }

    /// Drops every cached node: the next read of any page rebuilds it.
    pub fn evict_all(&self) {
        self.state().cache.clear();
    }

    /// Cached nodes something outside the cache still holds. Zero whenever
    /// no read is in progress: a tree never keeps a loaded node.
    pub fn held_outside_cache(&self) -> usize {
        self.state()
            .cache
            .values()
            .filter(|node| Arc::strong_count(node) > 1)
            .count()
    }

    /// Fails every later load of `page` until [`heal`](Self::heal).
    pub fn poison(&self, page: PageId) {
        self.state().poisoned.insert(page);
    }

    /// Clears every poisoned page.
    pub fn heal(&self) {
        self.state().poisoned.clear();
    }

    /// Every page persisted so far, oldest first.
    pub fn pages(&self) -> Vec<PageId> {
        (0..self.state().durable.len()).map(PageId).collect()
    }

    /// Successful loads and persists so far.
    pub fn counts(&self) -> (u64, u64) {
        let state = self.state();
        (state.loads, state.persists)
    }
}

impl<K, V, S> State<K, V, S> {
    fn admit(&mut self) -> Result<(), Fault> {
        if self.fault_per_mille > 0 && self.rng.below(1000) < self.fault_per_mille {
            return Err(Fault::Injected);
        }
        Ok(())
    }
}

/// A copy of `node` rebuilt through the validating constructors, with every
/// child link cold.
fn rebuild<K: Ord + Clone, V: Clone, S: Summary<K, V>>(
    node: &Node<K, V, S, PageId>,
) -> Result<Node<K, V, S, PageId>, Fault> {
    let rebuilt = match node.body() {
        NodeBody::Leaf(entries) => Node::leaf(entries.to_vec()),
        NodeBody::Branch(children) => {
            let mut cold = Vec::with_capacity(children.len());
            for child in children {
                let Link::Cold(handle) = child.link() else {
                    return Err(Fault::ResidentChild);
                };
                cold.push(Child::cold(
                    child.first().clone(),
                    child.len(),
                    child.summary().clone(),
                    *handle,
                ));
            }
            Node::branch(cold)
        }
    };
    rebuilt.map_err(|_| Fault::Malformed)
}

impl<K: Ord + Clone, V: Clone, S: Summary<K, V>> NodeStore<K, V, S> for FaultNodeStore<K, V, S> {
    type Handle = PageId;
    type Error = Fault;

    fn load(&self, handle: &PageId) -> Result<Arc<Node<K, V, S, PageId>>, Fault> {
        let mut guard = self.state();
        let state = &mut *guard;
        if state.poisoned.contains(handle) {
            return Err(Fault::Injected);
        }
        state.admit()?;
        state.loads += 1;
        if let Some(node) = state.cache.get(handle) {
            return Ok(Arc::clone(node));
        }
        let stored = state.durable.get(handle.0).ok_or(Fault::UnknownPage)?;
        let node = Arc::new(rebuild(stored)?);
        if state.cache.len() >= state.capacity {
            let len = state.cache.len();
            let victim = state.rng.index(len);
            // `victim` is drawn below the cache's length, so the key exists.
            if let Some(&key) = state.cache.keys().nth(victim) {
                state.cache.remove(&key);
            }
        }
        state.cache.insert(*handle, Arc::clone(&node));
        Ok(node)
    }

    fn persist(&self, node: &Node<K, V, S, PageId>) -> Result<PageId, Fault>
    where
        K: Clone,
        V: Clone,
        S: Clone,
    {
        let mut state = self.state();
        state.admit()?;
        let cold = rebuild(node)?;
        state.persists += 1;
        state.durable.push(cold);
        Ok(PageId(state.durable.len() - 1))
    }
}
