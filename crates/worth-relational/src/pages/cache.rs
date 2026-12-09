//! Decoded nodes, kept by page within a byte budget the store's envelope
//! sets.
//!
//! Each tree store keeps the nodes it decoded, keyed by page: a page is
//! immutable and its reference names its slot's generation, so a hit is
//! exactly the node a decode would produce. A hit clones one `Arc` and
//! allocates nothing. Every cache of a home charges one ledger; a charge
//! past the budget sweeps the caches with a CLOCK hand, dropping nodes not
//! read since the hand last passed, until the ledger is back within it.

use std::collections::BTreeMap;
use std::mem::{size_of, size_of_val};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use worth_id::usize_to_u64;
use worth_ptree::{Node, NodeBody};
use worth_store::PageRef;

/// Asks one cache to free `want` bytes; answers the bytes freed, or `None`
/// once the cache is gone.
type Sweep = Arc<dyn Fn(u64) -> Option<u64> + Send + Sync>;

/// The decoded bytes every cache of one home holds, against one budget.
pub(super) struct Ledger {
    budget: u64,
    held: AtomicU64,
    caches: Mutex<Vec<Sweep>>,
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

    fn caches(&self) -> MutexGuard<'_, Vec<Sweep>> {
        self.caches.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn register(&self, sweep: Sweep) {
        let mut caches = self.caches();
        caches.retain(|sweep| sweep(0).is_some());
        caches.push(sweep);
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
        let mut caches: Vec<Sweep> = self.caches().clone();
        let start = self.turn.fetch_add(1, Ordering::Relaxed);
        // Each charge starts its sweep one cache further round the ring.
        if let Some(turn) = start.checked_rem(caches.len()) {
            caches.rotate_left(turn);
        }
        for sweep in &caches {
            let over = self.held().saturating_sub(self.budget);
            if over == 0 {
                break;
            }
            let freed = sweep(over).unwrap_or(0);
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
    index: BTreeMap<PageRef, usize>,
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
                index: BTreeMap::new(),
                slots: Vec::new(),
                hand: 0,
            }),
        });
        let weak: Weak<Self> = Arc::downgrade(&cache);
        ledger.register(Arc::new(move |want| {
            weak.upgrade().map(|cache| cache.evict(want))
        }));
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
        let slot = ring.slots.get_mut(at)?;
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
            // The index names only positions of `slots`.
            if let Some(kept) = ring.index.get(&page).and_then(|at| ring.slots.get(*at)) {
                return kept.node.clone();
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

impl<K, V, S> NodeCache<K, V, S> {
    /// Drops nodes not read since the hand last passed them, until `want`
    /// bytes are freed or the hand has gone round twice; answers the bytes
    /// freed.
    fn evict(&self, want: u64) -> u64 {
        let mut ring = self.ring();
        let mut freed = 0;
        let mut steps = 2 * ring.slots.len();
        while freed < want && steps > 0 && !ring.slots.is_empty() {
            steps -= 1;
            let at = ring.hand % ring.slots.len();
            // `at` is reduced modulo the non-empty ring, so its slot exists.
            let read = ring
                .slots
                .get_mut(at)
                .is_some_and(|slot| std::mem::take(&mut slot.read));
            if read {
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
        NodeBody::Leaf(entries) => size_of_val(entries),
        NodeBody::Branch(children) => size_of_val(children),
    };
    usize_to_u64(size_of::<Node<K, V, S, PageRef>>() + body + parts)
}
