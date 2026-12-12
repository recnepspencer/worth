//! Decoded immutable nodes share one byte budget across all trees of a home.
//! New pages enter a probation FIFO. A second access promotes the page
//! directly, so choosing a victim never searches past referenced pages.
//! Give protected pages up to three quarters of the budget under pressure,
//! leaving room for new pages. A probation miss seen again in the bounded
//! history enters protected directly. This lets a new working set larger
//! than probation displace stale protected pages. Protected hits still
//! need only the tree lock and an Arc clone.

#[path = "cache/fifo.rs"]
mod fifo;
#[path = "cache/index.rs"]
mod index;
#[path = "cache/queues.rs"]
mod queues;

use std::mem::{size_of, size_of_val};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use worth_id::usize_to_u64;
use worth_ptree::{Node, NodeBody};
use worth_store::PageRef;

use index::Index;
use queues::{History, Position, Queues};

/// One home-wide order matters here. Sweeping trees in turn lets a cold
/// traversal in one tree displace the entire working set of another.
pub(super) struct Ledger {
    budget: u64,
    queues: Mutex<Queues>,
}

impl Ledger {
    pub(super) fn new(budget: u64) -> Self {
        Self {
            budget,
            queues: Mutex::default(),
        }
    }

    pub(super) fn held(&self) -> u64 {
        lock(&self.queues).held()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Resident<N> {
    node: Arc<N>,
    position: Position,
}

/// The ledger chooses a page. Its typed owner removes it.
/// Transfer the guard so a victim (possibly containing
/// another tree) can be dropped outside *both* locks.
type Sweep = Arc<dyn Fn(PageRef, MutexGuard<'_, Queues>) + Send + Sync>;

type Residents<K, V, S> = Arc<Mutex<Index<Resident<Node<K, V, S, PageRef>>>>>;

/// One tree store's decoded nodes.
pub(super) struct NodeCache<K, V, S> {
    ledger: Arc<Ledger>,
    index: Residents<K, V, S>,
    history: History,
    sweep: Sweep,
}

impl<K, V, S> NodeCache<K, V, S>
where
    K: Send + Sync + 'static,
    V: Send + Sync + 'static,
    S: Send + Sync + 'static,
{
    pub(super) fn new(ledger: &Arc<Ledger>) -> Arc<Self> {
        let index = Residents::<K, V, S>::default();
        // Tickets hold the typed index, never the NodeCache itself. Its
        // last handle unlinks all tickets before releasing the index.
        let owner = index.clone();
        let history = History::default();
        let evicted = history.clone();
        let sweep: Sweep = Arc::new(move |page, mut queues| {
            let mut entries = lock(&owner);
            let Some(victim) = entries.remove(page) else {
                return;
            };
            queues.evict(&victim.position, page, &evicted);
            drop(entries);
            drop(queues);
            drop(victim);
        });
        Arc::new(Self {
            ledger: ledger.clone(),
            index,
            history,
            sweep,
        })
    }
}

impl<K, V, S> NodeCache<K, V, S> {
    #[inline]
    pub(super) fn get(&self, page: PageRef) -> Option<Arc<Node<K, V, S, PageRef>>> {
        let mut index = lock(&self.index);
        let entry = index.get_mut(page)?;
        let node = entry.node.clone();
        if !entry.position.protected {
            drop(index);
            self.promote(page, &node);
        }
        Some(node)
    }

    #[inline(never)]
    fn promote(&self, page: PageRef, hit: &Arc<Node<K, V, S, PageRef>>) {
        let mut queues = lock(&self.ledger.queues);
        // The page could have been evicted and readmitted while switching
        // to ledger-first lock order. The old hit belongs to that Arc only.
        if let Some(entry) = lock(&self.index).get_mut(page)
            && Arc::ptr_eq(hit, &entry.node)
        {
            queues.promote(&mut entry.position);
        }
    }

    /// Admissions, promotions and removals always lock the ledger first.
    /// Recheck after releasing a victim. Another loader can have won the
    /// page or spent the space in the meantime.
    pub(super) fn keep(
        &self,
        page: PageRef,
        node: Node<K, V, S, PageRef>,
        body: usize,
    ) -> Arc<Node<K, V, S, PageRef>> {
        let bytes = footprint(&node, body);
        let node = Arc::new(node);
        let budget = self.ledger.budget;
        if bytes > budget {
            return node;
        }
        let mut recalled = false;
        loop {
            let mut queues = lock(&self.ledger.queues);
            let mut index = lock(&self.index);
            if let Some(kept) = index.get_mut(page) {
                if recalled {
                    queues.promote(&mut kept.position);
                }
                return kept.node.clone();
            }
            // Claim history before eviction can age out the oldest key.
            // Recheck on retries in case another loader admitted and then
            // evicted the same page while we dropped a victim.
            recalled |= queues.recall(&self.history, page);
            if bytes <= budget - queues.held() {
                let position = queues.push(page, bytes, self.sweep.clone(), recalled);
                index.insert(
                    page,
                    Resident {
                        node: node.clone(),
                        position,
                    },
                );
                return node;
            }
            drop(index);
            let Some((victim, sweep)) = queues.victim(budget) else {
                return node;
            };
            sweep(victim, queues);
        }
    }
}

impl<K, V, S> Drop for NodeCache<K, V, S> {
    fn drop(&mut self) {
        let mut queues = lock(&self.ledger.queues);
        lock(&self.index).for_each(&mut |entry| queues.remove(&entry.position));
        queues.forget(&self.history);
    }
}

/// What a decoded node holds: its page bytes, and its entries or children.
fn footprint<K, V, S>(node: &Node<K, V, S, PageRef>, body: usize) -> u64 {
    let parts = match node.body() {
        NodeBody::Leaf(entries) => size_of_val(entries),
        NodeBody::Branch(children) => size_of_val(children),
    };
    usize_to_u64(size_of::<Node<K, V, S, PageRef>>() + parts).saturating_add(usize_to_u64(body))
}
