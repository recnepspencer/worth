//! The window: a verified ring of retained items and each subscriber's
//! cursor into it.

use std::num::NonZeroUsize;
use std::sync::Arc;

use worth_exec::ChargedBytes;

use crate::delivery::signal::{Callback, Signal, Wakes};
use crate::kernel::{ring_catchup, ring_new, ring_push, ring_slot, Ring};
use crate::Error;

/// A subscriber of one [`DeliveryWindow`].
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SubscriberId(u64);

/// What a subscriber receives when it polls.
#[derive(Debug, Eq, PartialEq)]
pub enum Delivery<T> {
    /// The items published since its last poll, oldest first; empty when it
    /// is caught up.
    Items(Vec<Arc<T>>),
    /// It fell behind: `missed` items were evicted before it read them. Its
    /// next poll starts at the oldest item retained.
    Lagged { missed: u64 },
}

struct Subscriber {
    cursor: u64,
    signal: Option<Arc<Signal<Callback>>>,
    /// The publish count at which it caught up and asked to be woken.
    armed_at: Option<u64>,
}

/// A retained item and the bytes its publisher charged for it.
struct Retained<T> {
    item: Arc<T>,
    bytes: u64,
}

/// A window's byte bound and the charged bytes held under it.
struct ByteBound {
    max: u64,
    /// Exact: the sum of up to `capacity` charges of up to `u64::MAX` each
    /// fits, so neither the bound check nor eviction drifts.
    held: u128,
}

/// A bounded window of published items. Owned by its publisher; share it
/// as the embedding requires.
///
/// It retains at most `capacity` items and, when
/// [`with_max_bytes`](Self::with_max_bytes) sets one, at most that many
/// charged bytes: a publish that would pass either bound retires the oldest
/// items first, and an item larger than the byte bound on its own is
/// retired as it is published. A stalled subscriber therefore never holds
/// more than both bounds; it polls [`Delivery::Lagged`] with the exact
/// count it missed.
pub struct DeliveryWindow<T> {
    ring: Ring,
    slots: Vec<Option<Retained<T>>>,
    byte_bound: Option<Box<ByteBound>>,
    /// Ascending by id, which only grows. Most windows have one reader.
    subscribers: Vec<(u64, Subscriber)>,
    next_subscriber: u64,
    armed: Vec<Arc<Signal<Callback>>>,
}

impl<T> DeliveryWindow<T> {
    pub fn new(capacity: NonZeroUsize) -> Self {
        Self {
            ring: ring_new(worth_id::usize_to_u64(capacity.get())),
            slots: Vec::new(),
            byte_bound: None,
            subscribers: Vec::new(),
            next_subscriber: 0,
            armed: Vec::new(),
        }
    }

    /// The same window, retaining at most `max_bytes` of charged bytes as
    /// well as at most `capacity` items. Set it before publishing.
    #[must_use]
    pub fn with_max_bytes(mut self, max_bytes: ChargedBytes) -> Self {
        self.byte_bound = Some(Box::new(ByteBound {
            max: max_bytes.get(),
            held: self.charged(),
        }));
        self
    }

    pub fn capacity(&self) -> usize {
        usize::try_from(self.ring.capacity).unwrap_or(usize::MAX)
    }

    /// The byte bound, when one is set.
    pub fn max_bytes(&self) -> Option<ChargedBytes> {
        let bound = self.byte_bound.as_ref();
        bound.map(|bound| ChargedBytes::new(bound.max))
    }

    /// The charged bytes of every retained item, saturating at
    /// `u64::MAX` for an unbounded window holding more.
    pub fn retained_bytes(&self) -> ChargedBytes {
        let bound = self.byte_bound.as_ref();
        let held = bound.map_or_else(|| self.charged(), |bound| bound.held);
        ChargedBytes::new(u64::try_from(held).unwrap_or(u64::MAX))
    }

    /// The charged bytes, summed over every retained item.
    fn charged(&self) -> u128 {
        let retained = self.slots.iter().flatten();
        retained.map(|item| u128::from(item.bytes)).sum()
    }

    /// How many items are retained.
    pub fn len(&self) -> usize {
        // At most `capacity` items are retained, and the capacity is a
        // `usize`, so the count always fits.
        usize::try_from(self.ring.next - self.ring.oldest).unwrap_or(usize::MAX)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The sequence number the next published item takes.
    pub fn next_sequence(&self) -> u64 {
        self.ring.next
    }

    pub(super) fn pending(&self, subscriber: SubscriberId) -> bool {
        let state = self.find(subscriber);
        state.is_ok_and(|state| state.cursor != self.ring.next)
    }

    pub(super) fn observed(&self) -> bool {
        !self.subscribers.is_empty()
    }

    /// A subscriber that receives every item published from now on.
    pub fn subscribe(&mut self) -> SubscriberId {
        let id = self.next_subscriber;
        self.next_subscriber += 1;
        if self.subscribers.is_empty() {
            self.subscribers.reserve_exact(1);
        }
        let state = Subscriber {
            cursor: self.ring.next,
            signal: None,
            armed_at: None,
        };
        self.subscribers.push((id, state));
        SubscriberId(id)
    }

    pub fn unsubscribe(&mut self, subscriber: SubscriberId) -> Result<(), Error> {
        let at = self.position(subscriber)?;
        let (_, state) = self.subscribers.remove(at);
        self.disarm(state.signal.as_ref());
        Ok(())
    }

    /// Collect the current callback even when this subscriber has unread
    /// items. This leaves the cursor, retained data and next publish arm
    /// untouched. Notify after unlocking. Keeping the returned wakes alive
    /// across replacement or removal also defers the old callback's drop.
    pub fn wake(&self, subscriber: SubscriberId) -> Result<Wakes, Error> {
        let state = self.find(subscriber)?;
        Ok(Wakes(state.signal.iter().cloned().collect()))
    }

    /// Calls `callback` once each time an item arrives for `subscriber`
    /// after it caught up, so it knows to poll. A callback never runs
    /// nested in itself: a wake raised while it runs runs it again after.
    pub fn on_dirty(
        &mut self,
        subscriber: SubscriberId,
        callback: impl Fn() + Send + Sync + 'static,
    ) -> Result<(), Error> {
        self.replace(subscriber, callback)
    }

    pub(super) fn replace(
        &mut self,
        subscriber: SubscriberId,
        callback: impl Fn() + Send + Sync + 'static,
    ) -> Result<(), Error> {
        let next = self.ring.next;
        let state = self.subscriber(subscriber)?;
        let old = state.signal.replace(Signal::new(callback));
        state.armed_at = None;
        let caught_up = state.cursor == next;
        self.disarm(old.as_ref());
        if caught_up {
            self.arm(subscriber);
        }
        Ok(())
    }

    /// Publishes `item`, charged at no bytes, evicting the oldest item if
    /// the window is full. Amortized constant work, whatever the subscribers; returns
    /// the wakes owed to subscribers that were caught up.
    pub fn publish(&mut self, item: T) -> Wakes {
        self.publish_charged(item, ChargedBytes::ZERO)
    }

    /// Publishes `item`, which holds `bytes` while retained, retiring the
    /// oldest items until both the item and byte bounds hold again. Work is
    /// one step per retired item, whatever the subscribers; returns the
    /// wakes owed to subscribers that were caught up.
    pub fn publish_charged(&mut self, item: T, bytes: ChargedBytes) -> Wakes {
        self.insert(item, bytes).0
    }

    /// A count-only window evicts at most one retained payload. Return
    /// it so a shared publisher can release it after unlocking.
    pub(super) fn publish_deferred(&mut self, item: T) -> (Wakes, Option<Arc<T>>) {
        self.insert(item, ChargedBytes::ZERO)
    }

    fn insert(&mut self, item: T, bytes: ChargedBytes) -> (Wakes, Option<Arc<T>>) {
        let before = self.ring;
        let (ring, _evicted) = ring_push(before, self.retired_by(bytes.get()));
        let retired = self.release(&before, ring.oldest.min(before.next));
        self.ring = ring;
        self.grow();
        if ring.oldest < ring.next {
            let slot = ring_slot(&ring, ring.next - 1);
            let item = Arc::new(item);
            if let Some(retained) = self.slots.get_mut(slot) {
                *retained = Some(Retained {
                    item,
                    bytes: bytes.get(),
                });
                if let Some(bound) = &mut self.byte_bound {
                    bound.held += u128::from(bytes.get());
                }
            }
        }
        (Wakes(std::mem::take(&mut self.armed)), retired)
    }

    fn grow(&mut self) {
        // Before the first wrap each publication advances by one physical
        // slot, even when the byte bound immediately retires its item.
        // Grow geometrically, without reserving beyond the item bound.
        if self.slots.len() < self.capacity() {
            if self.slots.len() == self.slots.capacity() {
                let extra = self
                    .slots
                    .len()
                    .max(1)
                    .min(self.capacity() - self.slots.len());
                self.slots.reserve_exact(extra);
            }
            self.slots.push(None);
        }
    }

    /// How many items beyond the one the item bound evicts must leave so
    /// that the retained items and a new one of `incoming` bytes fit the
    /// byte bound: the oldest first, then the new item itself if it alone
    /// passes the bound.
    fn retired_by(&self, incoming: u64) -> u64 {
        let Some(bound) = self.byte_bound.as_deref() else {
            return 0;
        };
        let (ring, max_bytes) = (self.ring, u128::from(bound.max));
        let mut held = bound.held + u128::from(incoming);
        let mut seq = ring.oldest;
        if ring.next - ring.oldest == ring.capacity {
            held -= u128::from(self.bytes_at(seq));
            seq += 1;
        }
        let mut retired = 0;
        while held > max_bytes && seq < ring.next {
            held -= u128::from(self.bytes_at(seq));
            seq += 1;
            retired += 1;
        }
        retired + u64::from(held > max_bytes)
    }

    /// The charged bytes of the retained item numbered `seq`.
    fn bytes_at(&self, seq: u64) -> u64 {
        self.slots
            .get(ring_slot(&self.ring, seq))
            .and_then(Option::as_ref)
            .map_or(0, |retained| retained.bytes)
    }

    /// Only an unshared byte-bounded window can evict several items.
    fn release(&mut self, before: &Ring, until: u64) -> Option<Arc<T>> {
        let mut retired = None;
        for seq in before.oldest..until {
            let slot = self.slots.get_mut(ring_slot(before, seq));
            if let Some(retained) = slot.and_then(Option::take) {
                if let Some(bound) = &mut self.byte_bound {
                    bound.held -= u128::from(retained.bytes);
                }
                retired = Some(retained.item);
            }
        }
        retired
    }

    /// Everything published for `subscriber` since its last poll, or how
    /// many items it missed.
    pub fn poll(&mut self, subscriber: SubscriberId) -> Result<Delivery<T>, Error> {
        let ring = self.ring;
        let state = self.subscriber(subscriber)?;
        let catchup = ring_catchup(&ring, state.cursor);
        if catchup.missed > 0 {
            state.cursor = catchup.resume;
            return Ok(Delivery::Lagged {
                missed: catchup.missed,
            });
        }
        let items = (state.cursor..ring.next)
            .filter_map(|seq| {
                let retained = self.slots.get(ring_slot(&ring, seq))?.as_ref()?;
                Some(Arc::clone(&retained.item))
            })
            .collect();
        self.subscriber(subscriber)?.cursor = ring.next;
        self.arm(subscriber);
        Ok(Delivery::Items(items))
    }

    fn subscriber(&mut self, subscriber: SubscriberId) -> Result<&mut Subscriber, Error> {
        let at = self.position(subscriber)?;
        let held = self.subscribers.get_mut(at).map(|(_, state)| state);
        held.ok_or(Error::UnknownSubscriber {
            subscriber: subscriber.0,
        })
    }

    fn find(&self, subscriber: SubscriberId) -> Result<&Subscriber, Error> {
        let at = self.position(subscriber)?;
        let held = self.subscribers.get(at).map(|(_, state)| state);
        held.ok_or(Error::UnknownSubscriber {
            subscriber: subscriber.0,
        })
    }

    fn position(&self, subscriber: SubscriberId) -> Result<usize, Error> {
        self.subscribers
            .binary_search_by_key(&subscriber.0, |(id, _)| *id)
            .map_err(|_| Error::UnknownSubscriber {
                subscriber: subscriber.0,
            })
    }

    /// Drops a wake owed through `signal`.
    fn disarm(&mut self, signal: Option<&Arc<Signal<Callback>>>) {
        if let Some(signal) = signal {
            self.armed.retain(|armed| !Arc::ptr_eq(armed, signal));
        }
    }

    /// Owes `subscriber` a wake at the next publish, once.
    fn arm(&mut self, subscriber: SubscriberId) {
        let next = self.ring.next;
        let Ok(state) = self.subscriber(subscriber) else {
            return;
        };
        if state.armed_at == Some(next) {
            return;
        }
        if let Some(signal) = &state.signal {
            state.armed_at = Some(next);
            let signal = signal.clone();
            if self.armed.capacity() == 0 {
                self.armed.reserve_exact(1);
            }
            self.armed.push(signal);
        }
    }
}
