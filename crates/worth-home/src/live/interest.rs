//! Each query on one audience watch owns its predicate, footprint and listener.
use super::{AuthorityPosture, LiveChange};
use super::{
    Destination, Error, FieldRange, Interest, Listener, Live, Posting, Subscription, Watch,
};
use std::num::NonZeroUsize;
use std::sync::Arc;
use worth_signal::{Delivery, DeliveryWindow, DirtySignal, Wakes};

/// One subscription's changes, resets and silent posture adoption at one instant.
// v2-guard: plain-data
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Polled {
    /// Changes it may observe; none once it missed any.
    pub changes: Vec<Arc<LiveChange>>,
    /// Disclosed heads retained only when visible placements alone reset rows.
    pub placement_notices: Option<Vec<super::CommitNotice>>,
    /// What it missed: changes evicted before it read them, commits it
    /// could not be told about, or moves of its audience's posture (a
    /// grant window opening or lapsing with no commit included). Having
    /// missed any, it must resynchronize.
    pub lagged: u64,
    /// The posture it last adopted, with no lag after it: its fingerprint
    /// moved while the rights of every readable row stayed the same. A
    /// consumer keyed by the posture it read under may take this one as
    /// that posture rather than read afresh.
    pub readopted: Option<AuthorityPosture>,
}

impl Listener {
    pub(super) fn changes(capacity: NonZeroUsize) -> Self {
        let mut window = DeliveryWindow::new(capacity);
        let subscriber = window.subscribe();
        Self::Changes(Box::new((window, subscriber)))
    }
}

impl Interest {
    pub(super) fn new(range: Option<FieldRange>, listener: Listener) -> Self {
        Self {
            range,
            route: None,
            footprint: None,
            listener,
            lagged: 0,
            undecided_range: false,
            placement_resets: 0,
            readopted: false,
            interrupted: false,
            withdrawn: false,
        }
    }

    // A narrowed explicit range needs a disclosed position before it
    // can signal data. With no clock there is none. Remember the need
    // to resync even if the clock recovers before the next posture poll.
    pub(super) fn defer_range(&mut self) -> bool {
        self.undecided_range = self.range.is_some() && self.footprint.is_some();
        self.undecided_range
    }

    // The sole subscriber lives as long as its window. An interrupt must
    // reach it even if a data publish has already consumed the dirty edge.
    pub(super) fn wake(&self) -> Option<Wakes> {
        match &self.listener {
            Listener::Entry => None,
            Listener::Changes(stream) => stream.0.wake(stream.1).ok().filter(|w| !w.is_empty()),
            Listener::Invalidations(signal) => Some(signal.wake()),
        }
    }

    fn drain(&mut self, posture: super::AuthorityPosture) -> Result<Polled, Error> {
        let placements = std::mem::take(&mut self.placement_resets);
        let mut lagged = std::mem::take(&mut self.lagged)
            .max(u64::from(std::mem::take(&mut self.undecided_range)));
        // A silent adoption always installs the watch posture. A lag
        // in either order requires resync and consumes that adoption.
        let readopted = std::mem::take(&mut self.readopted)
            .then_some(posture)
            .filter(|_| lagged == 0);
        let Listener::Changes(stream) = &mut self.listener else {
            return Ok(Polled {
                lagged,
                readopted,
                ..Polled::default()
            });
        };
        let (window, subscriber) = stream.as_mut();
        match window.poll(*subscriber)? {
            Delivery::Items(changes) if lagged == 0 => {
                return Ok(Polled {
                    changes,
                    placement_notices: None,
                    lagged,
                    readopted,
                })
            }
            Delivery::Items(changes) if lagged == placements => {
                return Ok(Polled {
                    placement_notices: Some(changes.iter().map(|c| c.notice).collect()),
                    lagged,
                    ..Polled::default()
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
    pub(super) fn interests(&self) -> impl Iterator<Item = (u64, &Interest)> {
        self.first
            .iter()
            .map(|(id, value)| (*id, value.as_ref()))
            .chain(self.shared.iter().map(|(id, value)| (*id, value.as_ref())))
    }

    pub(super) fn interests_mut(&mut self) -> impl Iterator<Item = (u64, &mut Interest)> {
        self.first
            .iter_mut()
            .map(|(id, value)| (*id, value.as_mut()))
            .chain(
                self.shared
                    .iter_mut()
                    .map(|(id, value)| (*id, value.as_mut())),
            )
    }

    pub(super) fn interest(&mut self, id: u64) -> Result<&mut Interest, Error> {
        if let Some((_, first)) = self.first.as_mut().filter(|(key, _)| *key == id) {
            return Ok(first);
        }
        self.shared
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

    /// The fixed audience bound to this subscription at admission.
    pub fn audience(&self) -> (worth_id::BranchId, super::Reader) {
        (self.branch, self.reader)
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
        let original = watch.interest(self.interest)?;
        let range = original.range;
        let route = range.and(original.route.clone());
        ranges
            .get_mut(&self.branch)
            .ok_or(Error::Poisoned)?
            .replace(
                Destination {
                    watch: self.id,
                    interest,
                },
                None,
                Some(Posting::of(route.as_deref(), watch.posture)),
            );
        let mut delivery = Interest::new(
            range,
            Listener::changes(self.home.shared.config.live_capacity),
        );
        delivery.route = route;
        delivery.footprint = Some(Box::default());
        watch.shared.insert(interest, Box::new(delivery));
        live.next = next;
        Ok(Self {
            home: self.home.clone(),
            id: self.id,
            branch: self.branch,
            reader: self.reader,
            interest,
        })
    }

    /// Wake on the first unread change and on authority or disclosure
    /// interrupts, even with unread data. Overlapping raises coalesce.
    pub fn on_dirty(&self, callback: impl Fn() + Send + Sync + 'static) -> Result<(), Error> {
        let displaced = self.with(|watch| {
            let interest = watch.interest(self.interest)?;
            match &mut interest.listener {
                Listener::Entry => Err(Error::Poisoned),
                Listener::Changes(stream) => {
                    let (window, subscriber) = stream.as_mut();
                    let held = window.wake(*subscriber)?;
                    window.on_dirty(*subscriber, callback)?;
                    Ok(held)
                }
                Listener::Invalidations(signal) => {
                    let held = signal.wake();
                    *signal = DirtySignal::new(callback);
                    Ok(held)
                }
            }
        })?;
        // A captured subscription can take the live lock in its destructor.
        drop(displaced);
        Ok(())
    }

    /// Return just this query's observable changes and missed deliveries.
    /// A lag discards its window so the consumer resynchronizes.
    pub fn poll(&self) -> Result<Polled, Error> {
        let mut live = self.home.shared.live.lock().map_err(|_| Error::Poisoned)?;
        let Live {
            watches,
            ranges,
            authority,
            ..
        } = &mut *live;
        let watch = watches.get_mut(&self.id).ok_or(Error::Poisoned)?;
        let routes = ranges.get_mut(&self.branch).ok_or(Error::Poisoned)?;
        let state = self.home.observe_watch(self.branch, self.reader, false);
        let posture = authority.update(self.id, watch, state.ok());
        watch.repost(self.id, routes, posture, false);
        let adopted = watch.posture;
        watch.interest(self.interest)?.drain(adopted)
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        let Ok(mut live) = self.home.shared.live.lock() else {
            return;
        };
        let Live {
            watches, authority, ..
        } = &mut *live;
        let Some(watch) = watches.get_mut(&self.id) else {
            return;
        };
        let posture = watch.posture;
        let retired = if self.id == self.interest {
            watch.first.take().map(|(_, interest)| interest)
        } else {
            watch.shared.remove(&self.interest)
        };
        if watch.first.is_none() && watch.shared.is_empty() {
            authority.retire(self.id, watch);
            watches.remove(&self.id);
        }
        if let Some(query) = &retired
            && !matches!(query.listener, Listener::Entry)
            && let Some(routes) = live.ranges.get_mut(&self.branch)
        {
            routes.replace(
                self.destination(),
                Some(Posting::of(query.route.as_deref(), posture)),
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
