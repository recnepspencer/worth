//! Short-lived pins for an evictable page. A single reference count suffices
//! until distinct readers overlap. Then workers spread across independent counts
//! pointing at exactly the same node. Only the first use of a
//! slot and the one-time eviction need the owners lock.
use std::ops::Deref;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

// Bound per-root metadata while keeping wide worker pools off one another's
// reference counts. Only overlapping reads allocate the table, and each
// occupied slot adds one pin, irrespective of the number of lookups.
const SLOTS: usize = 64;

// A long-lived caller can outlast many generations of helper threads.
// Recycle their counter indices on exit so the next team doesn't end up
// sharing the caller's pin just because a thread ID wrapped. Counts only
// influence placement. The page lifetime is still entirely owned by Arc.
static READERS: [AtomicUsize; SLOTS] = [const { AtomicUsize::new(0) }; SLOTS];

struct Reader(usize);

impl Reader {
    fn register() -> Self {
        for (index, count) in READERS.iter().enumerate() {
            if count.load(Ordering::Relaxed) == 0
                && count
                    .compare_exchange(0, 1, Ordering::Relaxed, Ordering::Relaxed)
                    .is_ok()
            {
                return Self(index);
            }
        }
        // Wider teams can share pins without waiting for an index.
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let index = NEXT.fetch_add(1, Ordering::Relaxed) % SLOTS;
        if let Some(count) = READERS.get(index) {
            count.fetch_add(1, Ordering::Relaxed);
        }
        Self(index)
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        if let Some(count) = READERS.get(self.0) {
            count.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

thread_local! {
    static READER: Reader = Reader::register();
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
    first_reader: AtomicUsize,
    slots: OnceLock<Box<[Slot<T>]>>,
    owners: Mutex<Vec<Arc<Pin<T>>>>,
}

impl<T: Clone> Pins<T> {
    pub(super) fn new(value: T) -> Self {
        let first = Arc::new(Pin(value));
        Self {
            first: Arc::downgrade(&first),
            first_reader: AtomicUsize::new(SLOTS),
            slots: OnceLock::new(),
            owners: Mutex::new(vec![first]),
        }
    }

    pub(super) fn acquire(&self) -> Option<Arc<Pin<T>>> {
        // Other thread-local destructors can still read after Reader drops.
        let index = READER.try_with(|reader| reader.0).unwrap_or_default();
        // Nested lookups under a cursor share its pin. The index is only
        // a placement hint, so racing readers can safely share it too.
        if self.first_reader.load(Ordering::Relaxed) == index {
            return self.first.upgrade();
        }
        if self.slots.get().is_none() && self.first.strong_count() <= 1 {
            self.first_reader.store(index, Ordering::Relaxed);
            return self.first.upgrade();
        }
        let slots = self
            .slots
            .get_or_init(|| (0..SLOTS).map(|_| Slot::new()).collect());
        let Some(slot) = slots.get(index) else {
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
