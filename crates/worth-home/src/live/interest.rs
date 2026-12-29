//! Each query on one audience watch owns its predicate, footprint and listener.
use super::registration::Routes;
use super::{AuthorityPosture, CommitNotice, Reader};
use super::{
    Destination, Error, FieldRange, Interest, Listener, Live, Posting, Subscription, Watch,
};
use std::num::NonZeroUsize;
use std::sync::Arc;
use worth_relational::Schema;
use worth_signal::{Delivery, DeliveryWindow, DirtySignal, Wakes};

/// One subscription's changes, resets and silent posture adoption at one instant.
// v2-guard: plain-data
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Polled {
    /// Changes it may observe; none once it missed any, nor for a
    /// subscription that only [rereads](Subscription::reread_on).
    pub changes: Vec<Arc<CommitNotice>>,
    /// Disclosed heads retained only when visible placements alone reset rows.
    pub placement_notices: Option<Vec<CommitNotice>>,
    /// What it missed: changes evicted before it read them, commits it
    /// could not be told about, or moves of its audience's posture (a
    /// grant window opening or lapsing with no commit included). Having
    /// missed any, it must resynchronize.
    pub lagged: u64,
    /// A disclosure interruption, distinct from window overflow or placement alone.
    pub disclosure_changed: bool,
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

    /// Retains `change` if anyone will read it, and answers the wake owed.
    fn publish(&mut self, change: CommitNotice) -> Option<Wakes> {
        match self {
            Self::Entry => None,
            Self::Changes(stream) => Some(stream.0.publish(change)),
            Self::Dirty { signal, told } => (!std::mem::replace(told, true)).then(|| signal.wake()),
        }
    }

    fn reread(&mut self, signal: DirtySignal) -> Self {
        let told = false;
        std::mem::replace(self, Self::Dirty { signal, told })
    }
}

impl Interest {
    pub(super) fn new(range: Option<Box<FieldRange>>, listener: Listener) -> Self {
        Self {
            range,
            footprint: None,
            listener,
            lagged: 0,
            placement_resets: 0,
            widened: false,
            readopted: false,
            interrupted: false,
            withdrawn: false,
        }
    }

    /// Where this interest is posted, read from what it keeps: `None` for
    /// one no selector or table can route.
    pub(super) fn routes(&self, schema: &Schema, reader: Reader) -> Option<Routes> {
        match &self.range {
            Some(range) => range.routes(schema, reader),
            None => (self.footprint.as_deref()).map(|watch| Routes::of(schema, reader, watch)),
        }
    }

    pub(super) fn publish(&mut self, change: CommitNotice) -> Option<Wakes> {
        self.listener.publish(change)
    }

    // The sole subscriber lives as long as its window. An interrupt must
    // reach it even if a data publish has already consumed the dirty edge.
    pub(super) fn wake(&self) -> Option<Wakes> {
        match &self.listener {
            Listener::Entry => None,
            Listener::Changes(stream) => stream.0.wake(stream.1).ok().filter(|w| !w.is_empty()),
            Listener::Dirty { signal, .. } => Some(signal.wake()),
        }
    }

    fn drain(&mut self, posture: super::AuthorityPosture) -> Result<Polled, Error> {
        let placements = std::mem::take(&mut self.placement_resets);
        let mut lagged = std::mem::take(&mut self.lagged);
        let disclosure_changed = std::mem::take(&mut self.widened) || lagged > placements;
        // A silent adoption always installs the watch posture. A lag
        // in either order requires resync and consumes that adoption.
        let readopted = std::mem::take(&mut self.readopted)
            .then_some(posture)
            .filter(|_| lagged == 0);
        let stream = match &mut self.listener {
            Listener::Changes(stream) => stream,
            unread @ (Listener::Entry | Listener::Dirty { .. }) => {
                if let Listener::Dirty { told, .. } = unread {
                    *told = false;
                }
                return Ok(Polled {
                    lagged,
                    disclosure_changed,
                    readopted,
                    ..Polled::default()
                });
            }
        };
        let (window, subscriber) = stream.as_mut();
        match window.poll(*subscriber)? {
            Delivery::Items(changes) if lagged == 0 => {
                return Ok(Polled {
                    changes,
                    placement_notices: None,
                    lagged,
                    disclosure_changed,
                    readopted,
                })
            }
            Delivery::Items(changes) if lagged == placements => {
                return Ok(Polled {
                    placement_notices: Some(changes.iter().map(|c| **c).collect()),
                    lagged,
                    disclosure_changed,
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
            disclosure_changed,
            lagged,
            ..Polled::default()
        })
    }
}

impl Watch {
    pub(super) fn interests(&self) -> impl Iterator<Item = (u64, &Interest)> {
        (self.interests.iter()).map(|(id, interest)| (*id, interest.as_ref()))
    }

    pub(super) fn interests_mut(&mut self) -> impl Iterator<Item = (u64, &mut Interest)> {
        (self.interests.iter_mut()).map(|(id, interest)| (*id, interest.as_mut()))
    }

    pub(super) fn interest(&mut self, id: u64) -> Result<&mut Interest, Error> {
        let at = self.position(id).ok_or(Error::Poisoned)?;
        let held = self.interests.get_mut(at).ok_or(Error::Poisoned)?;
        Ok(held.1.as_mut())
    }

    fn position(&self, id: u64) -> Option<usize> {
        let found = self.interests.binary_search_by_key(&id, |(held, _)| *held);
        found.ok()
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
        let original = watch.interest(self.interest)?;
        let mut delivery = Interest::new(
            original.range.clone(),
            Listener::changes(self.home.shared.config.delivery.live_capacity),
        );
        delivery.footprint = Some(Arc::default());
        let routes = delivery.routes(&self.home.shared.schema, watch.reader);
        ranges.entry(watch.branch).or_default().replace(
            Destination {
                watch: self.id,
                interest,
            },
            None,
            Some(Posting::of(routes.as_ref(), watch.posture)),
        );
        watch.interests.push((interest, Box::new(delivery)));
        live.next = next;
        Ok(Self {
            home: self.home.clone(),
            id: self.id,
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
                // Its signal carries the callback already.
                Listener::Dirty { .. } => Err(Error::Poisoned),
            }
        })?;
        // A captured subscription can take the live lock in its destructor.
        drop(displaced);
        Ok(())
    }

    /// Raise `signal` as [`on_dirty`](Self::on_dirty) would call back, and
    /// retain no changes from now on: its reader re-reads the head, and its
    /// polls tell it lags alone.
    pub fn reread_on(&self, signal: DirtySignal) -> Result<(), Error> {
        let displaced =
            self.with(|watch| Ok(watch.interest(self.interest)?.listener.reread(signal)))?;
        // As above, a displaced callback retires outside the live lock.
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
        let (branch, reader) = (watch.branch, watch.reader);
        let routes = ranges.entry(branch).or_default();
        let state = self.home.observe_watch(branch, reader, false);
        let posture = authority.update(self.id, watch, state.ok());
        watch.repost(
            self.id,
            (&self.home.shared.schema, routes),
            posture,
            super::Impact::Reset,
        );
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
            watches,
            authority,
            records,
            ..
        } = &mut *live;
        let Some(watch) = watches.get_mut(&self.id) else {
            return;
        };
        let (branch, reader, posture) = (watch.branch, watch.reader, watch.posture);
        let retired = watch.position(self.interest);
        let retired = retired.map(|at| watch.interests.remove(at).1);
        // Queries that left keep no room on a watch that outlives them.
        let left = watch.interests.len();
        if left <= watch.interests.capacity() / 4 {
            watch.interests.shrink_to(left * 2);
        }
        if watch.interests.is_empty() {
            authority.retire(self.id, watch);
            watches.remove(&self.id);
        }
        let watched = retired
            .as_ref()
            .and_then(|query| query.footprint.as_deref());
        records.replace(self.destination(), watched, None);
        if let Some(query) = &retired
            && !matches!(query.listener, Listener::Entry)
            && let Some(routes) = live.ranges.get_mut(&branch)
        {
            let held = query.routes(&self.home.shared.schema, reader);
            routes.replace(
                self.destination(),
                Some(Posting::of(held.as_ref(), posture)),
                None,
            );
            if routes.is_empty() {
                live.ranges.remove(&branch);
            }
        }
        // User callbacks may own handles whose destructors take this lock.
        drop(live);
        drop(retired);
    }
}
