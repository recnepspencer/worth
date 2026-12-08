//! The window: a verified ring of retained items and each subscriber's
//! cursor into it.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::Arc;

use crate::delivery::signal::{DirtySignal, Wakes};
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
    signal: Option<Arc<DirtySignal>>,
    /// The publish count at which it caught up and asked to be woken.
    armed_at: Option<u64>,
}

/// A bounded window of published items. Owned by its publisher; share it
/// as the embedding requires.
pub struct DeliveryWindow<T> {
    ring: Ring,
    slots: Vec<Option<Arc<T>>>,
    subscribers: BTreeMap<u64, Subscriber>,
    next_subscriber: u64,
    armed: Vec<Arc<DirtySignal>>,
}

impl<T> DeliveryWindow<T> {
    pub fn new(capacity: NonZeroUsize) -> Self {
        Self {
            ring: ring_new(capacity.get() as u64),
            slots: (0..capacity.get()).map(|_| None).collect(),
            subscribers: BTreeMap::new(),
            next_subscriber: 0,
            armed: Vec::new(),
        }
    }

    pub fn capacity(&self) -> usize {
        self.slots.len()
    }

    /// How many items are retained.
    pub fn len(&self) -> usize {
        (self.ring.next - self.ring.oldest) as usize
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The sequence number the next published item takes.
    pub fn next_sequence(&self) -> u64 {
        self.ring.next
    }

    /// A subscriber that receives every item published from now on.
    pub fn subscribe(&mut self) -> SubscriberId {
        let id = self.next_subscriber;
        self.next_subscriber += 1;
        self.subscribers.insert(
            id,
            Subscriber {
                cursor: self.ring.next,
                signal: None,
                armed_at: None,
            },
        );
        SubscriberId(id)
    }

    pub fn unsubscribe(&mut self, subscriber: SubscriberId) -> Result<(), Error> {
        let state = self
            .subscribers
            .remove(&subscriber.0)
            .ok_or(Error::UnknownSubscriber {
                subscriber: subscriber.0,
            })?;
        self.disarm(state.signal.as_ref());
        Ok(())
    }

    /// Calls `callback` once each time an item arrives for `subscriber`
    /// after it caught up, so it knows to poll. A callback never runs
    /// nested in itself: a wake raised while it runs runs it again after.
    pub fn on_dirty(
        &mut self,
        subscriber: SubscriberId,
        callback: impl Fn() + Send + Sync + 'static,
    ) -> Result<(), Error> {
        let next = self.ring.next;
        let state = self.subscriber(subscriber)?;
        let old = state.signal.replace(DirtySignal::new(callback));
        state.armed_at = None;
        let caught_up = state.cursor == next;
        self.disarm(old.as_ref());
        if caught_up {
            self.arm(subscriber.0);
        }
        Ok(())
    }

    /// Publishes `item`, evicting the oldest item if the window is full.
    /// Constant work, whatever the subscribers; returns the wakes owed to
    /// subscribers that were caught up.
    pub fn publish(&mut self, item: T) -> Wakes {
        let (ring, _evicted) = ring_push(self.ring);
        self.ring = ring;
        let slot = ring_slot(&self.ring, self.ring.next - 1);
        self.slots[slot] = Some(Arc::new(item));
        Wakes(std::mem::take(&mut self.armed))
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
            .filter_map(|seq| self.slots[ring_slot(&ring, seq)].clone())
            .collect();
        self.subscriber(subscriber)?.cursor = ring.next;
        self.arm(subscriber.0);
        Ok(Delivery::Items(items))
    }

    fn subscriber(&mut self, subscriber: SubscriberId) -> Result<&mut Subscriber, Error> {
        self.subscribers
            .get_mut(&subscriber.0)
            .ok_or(Error::UnknownSubscriber {
                subscriber: subscriber.0,
            })
    }

    /// Drops a wake owed through `signal`.
    fn disarm(&mut self, signal: Option<&Arc<DirtySignal>>) {
        if let Some(signal) = signal {
            self.armed.retain(|armed| !Arc::ptr_eq(armed, signal));
        }
    }

    /// Owes `subscriber` a wake at the next publish, once.
    fn arm(&mut self, subscriber: u64) {
        let next = self.ring.next;
        let Some(state) = self.subscribers.get_mut(&subscriber) else {
            return;
        };
        if state.armed_at == Some(next) {
            return;
        }
        if let Some(signal) = &state.signal {
            state.armed_at = Some(next);
            self.armed.push(Arc::clone(signal));
        }
    }
}
