//! Short-lived pins for an evictable page. A single reference count suffices
//! until two readers overlap. Then workers spread across independent counts
//! pointing at exactly the same node. Only the first use of a
//! slot and the one-time eviction need the owners lock.
use std::ops::Deref;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

// Bound per-root metadata while keeping wide worker pools off one another's
// reference counts. Only overlapping reads allocate the table, and each
// occupied slot adds one pin, irrespective of the number of lookups.
const SLOTS: usize = 64;

thread_local! {
    // Collisions affect throughput only. A thread keeps its slot across roots.
    static SLOT: usize = {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        NEXT.fetch_add(1, Ordering::Relaxed) % SLOTS
    };
}

#[repr(align(64))]
pub(crate) struct Pin<T>(T);

impl<T> Deref for Pin<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

type Slot<T> = OnceLock<Weak<Pin<T>>>;

pub(super) struct Pins<T> {
    first: Weak<Pin<T>>,
    slots: OnceLock<Box<[Slot<T>]>>,
    owners: Mutex<Vec<Arc<Pin<T>>>>,
}

impl<T: Clone> Pins<T> {
    pub(super) fn new(value: T) -> Self {
        let first = Arc::new(Pin(value));
        Self {
            first: Arc::downgrade(&first),
            slots: OnceLock::new(),
            owners: Mutex::new(vec![first]),
        }
    }

    pub(super) fn acquire(&self) -> Option<Arc<Pin<T>>> {
        if self.slots.get().is_none() && self.first.strong_count() <= 1 {
            return self.first.upgrade();
        }
        let slots = self
            .slots
            .get_or_init(|| (0..SLOTS).map(|_| Slot::new()).collect());
        let Some(slot) = slots.get(SLOT.with(|slot| *slot)) else {
            return self.first.upgrade();
        };
        slot.get_or_init(|| {
            let mut owners = self.owners.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(first) = owners.first() else {
                return Weak::new();
            };
            let pin = Arc::new(Pin(first.0.clone()));
            let weak = Arc::downgrade(&pin);
            owners.push(pin);
            weak
        })
        .upgrade()
    }

    pub(super) fn release(&self) {
        let old = std::mem::take(&mut *self.owners.lock().unwrap_or_else(PoisonError::into_inner));
        drop(old);
    }
}
