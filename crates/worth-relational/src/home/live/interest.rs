//! Each query on one audience watch owns its predicate, footprint and delivery window.
use super::{Error, FieldRange, Interest, Polled, RangeKey, Subscription, Wake, Watch};
use crate::view::WatchFootprint;
use std::{num::NonZeroUsize, sync::Arc};
use worth_signal::{Delivery, DeliveryWindow};

impl Interest {
    pub(super) fn new(capacity: NonZeroUsize, range: Option<FieldRange>) -> Self {
        let mut window = DeliveryWindow::new(capacity);
        let subscriber = window.subscribe();
        Self {
            range,
            footprint: None,
            window,
            subscriber,
            lagged: 0,
            readopted: None,
            interrupted: false,
            dirty: None,
        }
    }

    fn drain(&mut self) -> Result<Polled, Error> {
        let mut lagged = std::mem::take(&mut self.lagged);
        let readopted = self.readopted.take();
        match self.window.poll(self.subscriber)? {
            Delivery::Items(changes) if lagged == 0 => {
                return Ok(Polled {
                    changes,
                    lagged,
                    readopted,
                })
            }
            Delivery::Items(_) => {}
            Delivery::Lagged { missed } => {
                // Resync reads the current head. Discard the retained tail
                // and rearm the next wake while publication is still locked.
                drop(self.window.poll(self.subscriber)?);
                lagged += missed;
            }
        }
        Ok(Polled {
            lagged,
            ..Polled::default()
        })
    }
}

impl Watch {
    pub(super) fn interest(&mut self, id: u64) -> Result<&mut Interest, Error> {
        self.interests.get_mut(&id).ok_or(Error::Poisoned)
    }
}

impl Subscription {
    pub(super) fn with<R>(
        &self,
        f: impl FnOnce(&mut Watch) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let mut live = self.home.shared.live.lock().map_err(|_| Error::Poisoned)?;
        let watch = live.watches.get_mut(&self.id).ok_or(Error::Poisoned)?;
        f(watch)
    }

    /// Add an independently paced query to this watch. Initially empty,
    /// it starts receiving rows when narrowed to its own footprint.
    pub fn share(&self) -> Result<Self, Error> {
        let mut live = self.home.shared.live.lock().map_err(|_| Error::Poisoned)?;
        let interest = live.next;
        live.next = interest.checked_add(1).ok_or(Error::Poisoned)?;
        // An explicit aspect range bounds the subscription. An inferred
        // row equality belongs only to the particular query that chose it.
        let range = live
            .watches
            .get_mut(&self.id)
            .ok_or(Error::Poisoned)?
            .interest(self.interest)?
            .range
            .filter(|r| matches!(r.key, RangeKey::Aspect(..)));
        if let Some(range) = range {
            live.register(interest, range)?;
        }
        let mut delivery = Interest::new(self.home.shared.config.live_capacity, range);
        delivery.footprint = Some(WatchFootprint::new());
        live.watches
            .get_mut(&self.id)
            .ok_or(Error::Poisoned)?
            .interests
            .insert(interest, delivery);
        Ok(Self {
            home: self.home.clone(),
            id: self.id,
            branch: self.branch,
            reader: self.reader,
            interest,
        })
    }

    /// Calls the callback once when this interest leaves the caught-up state.
    pub fn on_dirty(&self, callback: impl Fn() + Send + Sync + 'static) -> Result<(), Error> {
        let callback: Wake = Arc::new(callback);
        self.with(|watch| {
            let interest = watch.interest(self.interest)?;
            let wake = callback.clone();
            interest
                .window
                .on_dirty(interest.subscriber, move || wake())?;
            interest.dirty = Some(callback);
            Ok(())
        })
    }

    /// Return just this query's observable changes and missed deliveries.
    /// A lag discards its window so the consumer resynchronizes.
    pub fn poll(&self) -> Result<Polled, Error> {
        self.with(|watch| {
            let posture = self.home.posture(self.branch, self.reader);
            watch.repost(posture.ok());
            watch.interest(self.interest)?.drain()
        })
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        let Ok(mut live) = self.home.shared.live.lock() else {
            return;
        };
        let Some(watch) = live.watches.get_mut(&self.id) else {
            return;
        };
        let retired = watch.interests.remove(&self.interest);
        if watch.interests.is_empty() {
            live.watches.remove(&self.id);
        }
        if let Some(range) = retired.as_ref().and_then(|i| i.range) {
            live.unregister(self.interest, range);
        }
        // User callbacks may own handles whose destructors take this lock.
        drop(live);
        drop(retired);
    }
}
