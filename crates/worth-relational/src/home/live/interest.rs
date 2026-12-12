//! Each query on one audience watch owns its predicate, footprint and delivery window.
use super::{
    Destination, Error, FieldRange, Interest, Live, Polled, Posting, RangeKey, Subscription, Wake,
    Watch,
};
use crate::view::WatchFootprint;
use std::{num::NonZeroUsize, sync::Arc};
use worth_signal::{Delivery, DeliveryWindow};

impl Interest {
    pub(super) fn new(
        capacity: NonZeroUsize,
        range: Option<FieldRange>,
        dirty: Option<Wake>,
    ) -> Self {
        let window = dirty.is_none().then(|| {
            let mut window = DeliveryWindow::new(capacity);
            let subscriber = window.subscribe();
            Box::new((window, subscriber))
        });
        Self {
            range,
            footprint: None,
            window,
            lagged: 0,
            readopted: None,
            interrupted: false,
            withdrawn: false,
            dirty,
        }
    }

    fn drain(&mut self) -> Result<Polled, Error> {
        let mut lagged = std::mem::take(&mut self.lagged);
        let readopted = self.readopted.take();
        let Some((window, subscriber)) = self.window.as_deref_mut() else {
            return Ok(Polled {
                lagged,
                readopted,
                ..Polled::default()
            });
        };
        match window.poll(*subscriber)? {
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
                drop(window.poll(*subscriber)?);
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
        self.interests
            .get_mut(&id)
            .map(Box::as_mut)
            .ok_or(Error::Poisoned)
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
        let next = interest.checked_add(1).ok_or(Error::Poisoned)?;
        let Live {
            watches, ranges, ..
        } = &mut *live;
        let watch = watches.get_mut(&self.id).ok_or(Error::Poisoned)?;
        // An explicit aspect range bounds the subscription. An inferred
        // row equality belongs only to the particular query that chose it.
        let range = watch
            .interest(self.interest)?
            .range
            .filter(|r| matches!(r.key, RangeKey::Aspect(..)));
        ranges
            .get_mut(&self.branch)
            .ok_or(Error::Poisoned)?
            .replace(
                Destination {
                    watch: self.id,
                    interest,
                },
                None,
                Some(Posting::of(range, watch.posture)),
            );
        let mut delivery = Interest::new(self.home.shared.config.live_capacity, range, None);
        delivery.footprint = Some(WatchFootprint::new());
        watch.interests.insert(interest, Box::new(delivery));
        live.next = next;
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
            if let Some((window, subscriber)) = interest.window.as_deref_mut() {
                let wake = callback.clone();
                window.on_dirty(*subscriber, move || wake())?;
            }
            interest.dirty = Some(callback);
            Ok(())
        })
    }

    /// Return just this query's observable changes and missed deliveries.
    /// A lag discards its window so the consumer resynchronizes.
    pub fn poll(&self) -> Result<Polled, Error> {
        let mut live = self.home.shared.live.lock().map_err(|_| Error::Poisoned)?;
        let Live {
            watches, ranges, ..
        } = &mut *live;
        let watch = watches.get_mut(&self.id).ok_or(Error::Poisoned)?;
        let routes = ranges.get_mut(&self.branch).ok_or(Error::Poisoned)?;
        let posture = self.home.posture(self.branch, self.reader);
        watch.repost(self.id, routes, posture.ok());
        watch.interest(self.interest)?.drain()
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
        let posture = watch.posture;
        let retired = watch.interests.remove(&self.interest);
        if watch.interests.is_empty() {
            live.watches.remove(&self.id);
        }
        if let Some(query) = &retired
            && let Some(routes) = live.ranges.get_mut(&self.branch)
        {
            routes.replace(
                self.destination(),
                Some(Posting::of(query.range, posture)),
                None,
            );
            if routes.is_empty() {
                live.ranges.remove(&self.branch);
            }
        }
        // User callbacks may own handles whose destructors take this lock.
        drop(live);
        drop(retired);
    }
}
