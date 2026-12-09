//! Decoded nodes, kept by page within a byte budget the store's envelope
//! sets.
//!
//! Each tree store keeps the nodes it decoded, keyed by page: a page is
//! immutable and its reference names its slot's generation, so a hit is
//! exactly the node a decode would produce. A hit clones one `Arc` and
//! allocates nothing. Every cache of a home charges one ledger; a charge
//! past the budget sweeps the caches with a CLOCK hand, dropping nodes not
//! read since the hand last passed, until the ledger is back within it.

use std::collections::HashMap;
use std::mem::size_of;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use worth_ptree::{Child, Node, NodeBody};
use worth_store::PageRef;

/// A cache the ledger can ask to free bytes.
pub(super) trait Evict: Send + Sync {
    /// Drops nodes not read since the hand last passed them, until `want`
    /// bytes are freed or the hand has gone round twice; answers the bytes
    /// freed.
    fn evict(&self, want: u64) -> u64;
}

/// The decoded bytes every cache of one home holds, against one budget.
pub(super) struct Ledger {
    budget: u64,
    held: AtomicU64,
    caches: Mutex<Vec<Weak<dyn Evict>>>,
    turn: AtomicUsize,
}

impl Ledger {
    pub(super) fn new(budget: u64) -> Self {
        Self {
            budget,
            held: AtomicU64::new(0),
            caches: Mutex::new(Vec::new()),
            turn: AtomicUsize::new(0),
        }
    }

    pub(super) fn held(&self) -> u64 {
        self.held.load(Ordering::Relaxed)
    }

    fn caches(&self) -> MutexGuard<'_, Vec<Weak<dyn Evict>>> {
        self.caches.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn register(&self, cache: Weak<dyn Evict>) {
        let mut caches = self.caches();
        caches.retain(|cache| cache.strong_count() > 0);
        caches.push(cache);
    }

    fn release(&self, bytes: u64) {
        self.held.fetch_sub(bytes, Ordering::Relaxed);
    }

    /// Charges `bytes`, sweeping the caches back within the budget.
    fn charge(&self, bytes: u64) {
        let held = self.held.fetch_add(bytes, Ordering::Relaxed) + bytes;
        if held <= self.budget {
            return;
        }
        let caches: Vec<Arc<dyn Evict>> = self.caches().iter().filter_map(Weak::upgrade).collect();
        let start = self.turn.fetch_add(1, Ordering::Relaxed);
        for at in 0..caches.len() {
            let over = self.held().saturating_sub(self.budget);
            if over == 0 {
                break;
            }
            let freed = caches[(start + at) % caches.len()].evict(over);
            self.release(freed);
        }
    }
}

struct Slot<N> {
    page: PageRef,
    node: Arc<N>,
    bytes: u64,
    read: bool,
}

struct Ring<N> {
    index: HashMap<PageRef, usize>,
    slots: Vec<Slot<N>>,
    hand: usize,
}

/// One tree store's decoded nodes.
pub(super) struct NodeCache<K, V, S> {
    ledger: Arc<Ledger>,
    ring: Mutex<Ring<Node<K, V, S, PageRef>>>,
}

impl<K, V, S> NodeCache<K, V, S>
where
    K: Send + Sync + 'static,
    V: Send + Sync + 'static,
    S: Send + Sync + 'static,
{
    /// An empty cache charging `ledger`.
    pub(super) fn new(ledger: &Arc<Ledger>) -> Arc<Self> {
        let cache = Arc::new(Self {
            ledger: ledger.clone(),
            ring: Mutex::new(Ring {
                index: HashMap::new(),
                slots: Vec::new(),
                hand: 0,
            }),
        });
        let weak: Weak<dyn Evict> = Arc::downgrade(&cache) as Weak<dyn Evict>;
        ledger.register(weak);
        cache
    }
}

impl<K, V, S> NodeCache<K, V, S> {
    fn ring(&self) -> MutexGuard<'_, Ring<Node<K, V, S, PageRef>>> {
        self.ring.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The node decoded from `page`, if kept.
    pub(super) fn get(&self, page: PageRef) -> Option<Arc<Node<K, V, S, PageRef>>> {
        let mut ring = self.ring();
        let at = *ring.index.get(&page)?;
        let slot = &mut ring.slots[at];
        slot.read = true;
        Some(slot.node.clone())
    }

    /// Keeps `node`, decoded from `page` of `body` bytes, and answers the
    /// node kept for the page.
    pub(super) fn keep(
        &self,
        page: PageRef,
        node: Node<K, V, S, PageRef>,
        body: usize,
    ) -> Arc<Node<K, V, S, PageRef>> {
        let bytes = footprint(&node, body);
        let node = Arc::new(node);
        {
            let mut ring = self.ring();
            if let Some(at) = ring.index.get(&page) {
                return ring.slots[*at].node.clone();
            }
            let at = ring.slots.len();
            ring.slots.push(Slot {
                page,
                node: node.clone(),
                bytes,
                read: false,
            });
            ring.index.insert(page, at);
        }
        self.ledger.charge(bytes);
        node
    }
}

impl<K, V, S> Evict for NodeCache<K, V, S>
where
    K: Send + Sync,
    V: Send + Sync,
    S: Send + Sync,
{
    fn evict(&self, want: u64) -> u64 {
        let mut ring = self.ring();
        let mut freed = 0;
        let mut steps = 2 * ring.slots.len();
        while freed < want && steps > 0 && !ring.slots.is_empty() {
            steps -= 1;
            let at = ring.hand % ring.slots.len();
            if std::mem::take(&mut ring.slots[at].read) {
                ring.hand = at + 1;
                continue;
            }
            let gone = ring.slots.swap_remove(at);
            ring.index.remove(&gone.page);
            if let Some(moved) = ring.slots.get(at) {
                let page = moved.page;
                ring.index.insert(page, at);
            }
            ring.hand = at;
            freed += gone.bytes;
        }
        freed
    }
}

impl<K, V, S> Drop for NodeCache<K, V, S> {
    fn drop(&mut self) {
        let ring = self.ring.get_mut().unwrap_or_else(PoisonError::into_inner);
        let held: u64 = ring.slots.iter().map(|slot| slot.bytes).sum();
        self.ledger.release(held);
    }
}

/// What a decoded node holds: its page bytes, and its entries or children.
fn footprint<K, V, S>(node: &Node<K, V, S, PageRef>, body: usize) -> u64 {
    let parts = match node.body() {
        NodeBody::Leaf(entries) => entries.len() * size_of::<(K, V)>(),
        NodeBody::Branch(children) => children.len() * size_of::<Child<K, V, S, PageRef>>(),
    };
    (size_of::<Node<K, V, S, PageRef>>() + body + parts) as u64
}
