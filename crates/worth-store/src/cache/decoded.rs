//! Decoded page contents, kept under the same ceiling as page frames.
//!
//! A [`DecodedCache`] owns its nodes in one typed map. Each node also has an
//! entry in its page's cache shard, so the shard's budget and CLOCK hand
//! treat it like a frame. A hit touches only the typed map: it marks the
//! node used, and the hand asks for that mark when it wants the node's room.
//!
//! Locks go shard first, then map. An evicted node may own trees and pins
//! whose drops take store locks, so it always leaves through [`Evicted`],
//! dropped once every cache and page-table lock is released.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

use worth_id::HomeId;

use crate::cache::entry::NodeCharge;
use crate::{PageRef, SharedCachePool};

/// Nodes a shard let go, each behind the closure that drops it.
pub(crate) type Evicted = Vec<Box<dyn FnOnce() + Send>>;

/// How a shard asks a typed cache for a node back.
pub(super) enum Asked {
    /// Only if no reader has used the node since the last time it was asked.
    IfUnused,
    Always,
}

pub(super) enum Released {
    /// The node was used, and stays. Its mark is cleared.
    Kept,
    /// The node is out of its cache; `None` when it had already left.
    Gone(Option<Box<dyn FnOnce() + Send>>),
}

/// The typed cache a shard's node charge belongs to.
pub(super) type NodeOwner = Arc<dyn Fn(PageRef, Asked) -> Released + Send + Sync>;

struct Kept<T> {
    node: Arc<T>,
    used: AtomicBool,
}

type Nodes<T> = Arc<RwLock<BTreeMap<PageRef, Kept<T>>>>;

/// Immutable values decoded from one home's pages, by page. They share
/// their [`SharedCachePool`]'s `cache_bytes` with every page frame and every
/// other decoded cache of every home on the pool, and the pool's one
/// eviction policy decides which of them leaves.
pub struct DecodedCache<T> {
    pool: SharedCachePool,
    home: HomeId,
    id: u64,
    nodes: Nodes<T>,
    owner: NodeOwner,
}

impl<T: Send + Sync + 'static> DecodedCache<T> {
    pub(crate) fn new(pool: SharedCachePool, home: HomeId) -> Self {
        let nodes = Nodes::<T>::default();
        let held = nodes.clone();
        let owner: NodeOwner = Arc::new(move |page, asked| {
            let mut nodes = held.write().unwrap_or_else(PoisonError::into_inner);
            if let (Some(kept), Asked::IfUnused) = (nodes.get_mut(&page), asked)
                && std::mem::take(kept.used.get_mut())
            {
                return Released::Kept;
            }
            Released::Gone(nodes.remove(&page).map(|kept| {
                let leave: Box<dyn FnOnce() + Send> = Box::new(move || drop(kept));
                leave
            }))
        });
        Self {
            id: pool.next_decoded_cache(),
            pool,
            home,
            nodes,
            owner,
        }
    }
}

impl<T> DecodedCache<T> {
    /// Keeps `node`, decoded from `page`, charged at `bytes`. A node already
    /// kept for the page wins, and is answered instead. When the page's
    /// shard has no room the node is answered without being kept.
    pub fn keep(&self, page: PageRef, node: T, bytes: u64) -> Arc<T> {
        let node = Arc::new(node);
        // Declared before the shard guard, so evicted nodes drop after it.
        let mut evicted = Evicted::new();
        let mut shard = self.pool.shard_for(self.home, page.slot());
        if let Some(kept) = self.get(page) {
            return kept;
        }
        let charge = NodeCharge {
            home: self.home,
            cache: self.id,
            page,
            bytes,
            owner: self.owner.clone(),
        };
        let envelope = self.pool.envelope().for_shard();
        if shard.charge(&envelope, charge, &mut evicted).is_ok() {
            let kept = Kept {
                node: node.clone(),
                used: AtomicBool::new(false),
            };
            self.nodes
                .write()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(page, kept);
        }
        node
    }

    /// The node kept for `page`.
    pub fn get(&self, page: PageRef) -> Option<Arc<T>> {
        let nodes = self.nodes.read().unwrap_or_else(PoisonError::into_inner);
        let kept = nodes.get(&page)?;
        // Readers only set this bit. The CLOCK hand clears it under the
        // exclusive guard, so a hot page needs no further writes here.
        if !kept.used.load(Ordering::Relaxed) {
            kept.used.store(true, Ordering::Relaxed);
        }
        Some(kept.node.clone())
    }
}

impl<T> Drop for DecodedCache<T> {
    fn drop(&mut self) {
        let nodes =
            std::mem::take(&mut *self.nodes.write().unwrap_or_else(PoisonError::into_inner));
        for page in nodes.keys() {
            self.pool
                .shard_for(self.home, page.slot())
                .discharge(self.home, self.id, *page);
        }
    }
}
