//! A slot evaluates once per wake, regardless of how many peers consume
//! it. A peer holds a cursor into the slot's revisions, not a copy of the
//! page or a task.
use crate::{
    codec::Change,
    wire::{self, Encoded},
    Error, WorthFrame,
};
use serde_json::Value;
use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use worth_query_host::{
    BranchId, DeliveryCursor, EntityId, LiveStreamController, PurposeId, Session, SharedWindow,
    Wakes,
};

/// Publications that carry no value. A listener acts once, then hears
/// nothing more until its cursor catches up.
pub(crate) type Alarm = SharedWindow<()>;

/// The current revision and the one before it.
const REVISIONS: NonZeroUsize = NonZeroUsize::MIN.saturating_add(1);

// Grants bound to a purpose open rights only under it, so one principal acting
// for two purposes is two audiences.
type Audience = (BranchId, EntityId, Option<PurposeId>);
// A route can add a different codec, group or pace to a declared query.
type Projection = (&'static str, &'static str);
type Key = (Audience, Projection, Vec<u8>);

pub(crate) struct Streams<P> {
    audiences: BTreeMap<Audience, Weak<LiveStreamController<P>>>,
    slots: BTreeMap<Key, Weak<Slot>>,
}

impl<P> Default for Streams<P> {
    fn default() -> Self {
        Self {
            audiences: BTreeMap::new(),
            slots: BTreeMap::new(),
        }
    }
}

impl<P: 'static> Streams<P> {
    pub(crate) fn join(
        &mut self,
        session: Session<P>,
        projection: Projection,
        params: &Value,
        reactor: &Arc<Alarm>,
        open: impl FnOnce(Arc<LiveStreamController<P>>, Arc<Alarm>) -> Result<Source, Error>,
    ) -> Result<Peer, Error> {
        // Check branch access before the route decodes parameters. The slot owns continuity.
        let audience = (
            session.pin()?.branch(),
            session.principal(),
            session.purpose(),
        );
        let key = (audience, projection, wire::canonical(params)?);
        self.slots.retain(|_, s| s.strong_count() > 0);
        self.audiences.retain(|_, s| s.strong_count() > 0);
        let held = self.slots.get(&key).and_then(Weak::upgrade);
        let slot = if let Some(slot) = held.filter(|slot| slot.continuous()) {
            slot
        } else {
            let controller = match self.audiences.get(&audience).and_then(Weak::upgrade) {
                Some(c) => c,
                None => {
                    let c = Arc::new(session.live_streams()?);
                    self.audiences.insert(audience, Arc::downgrade(&c));
                    c
                }
            };
            let dirty = Arc::new(Alarm::new(NonZeroUsize::MIN));
            let mut source = open(controller, dirty.clone())?;
            let (first, boundary) = source.evaluate()?;
            let Change::Page(page, _) = first else {
                return Err(Error::Busy);
            };
            let slot = Arc::new(Slot {
                dirty,
                revisions: SharedWindow::new(REVISIONS),
                state: Mutex::new(Some(State {
                    source,
                    boundary,
                    latest: Arc::new(Latest::new(page, None)?),
                })),
            });
            self.slots.insert(key, Arc::downgrade(&slot));
            slot
        };
        Peer::join(slot, reactor)
    }
}

pub(crate) type Source = crate::LiveSource<Change>;

/// One shared evaluation. A started packet holds it past its peer, so the
/// authority window still fences the bytes left to drain.
pub(crate) struct Slot {
    dirty: Arc<Alarm>,
    revisions: SharedWindow<Arc<Latest>>,
    state: Mutex<Option<State>>,
}

impl Slot {
    /// When the audience's authority next changes. This is independent of
    /// the next debounce or evaluation deadline.
    pub fn boundary(&self) -> Option<i64> {
        self.state.lock().ok()?.as_ref()?.boundary
    }

    pub fn authorized(&self, now: i64) -> bool {
        self.boundary().is_none_or(|at| now < at) && self.continuous()
    }

    fn continuous(&self) -> bool {
        self.state.lock().is_ok_and(|held| {
            held.as_ref()
                .is_some_and(|state| matches!(state.source.posture(), Ok(Some(_))))
        })
    }
}

struct State {
    source: Source,
    boundary: Option<i64>,
    latest: Arc<Latest>,
}

struct Latest {
    cursor: String,
    reset: Encoded,
    delta: Option<Encoded>,
}

impl Latest {
    fn new(page: Value, delta: Option<Vec<Value>>) -> Result<Self, Error> {
        let cursor = wire::cursor(&page)?;
        let reset = Encoded::new(&WorthFrame::Reset {
            page,
            cursor: cursor.clone(),
        })?;
        let delta = delta
            .map(|changes| {
                Encoded::new(&WorthFrame::Delta {
                    changes,
                    cursor: cursor.clone(),
                })
            })
            .transpose()?;
        Ok(Self {
            cursor,
            reset,
            delta,
        })
    }
}

impl State {
    fn refresh(&mut self, revisions: &SharedWindow<Arc<Latest>>) -> Result<Option<Wakes>, Error> {
        let (change, boundary) = self.source.evaluate()?;
        self.boundary = boundary;
        let (page, changes) = match change {
            // The reactor observes the live graph directly through the fence.
            Change::Pending(_wake) => return Ok(None),
            Change::Quiet => return Ok(None),
            Change::Page(page, changes) => (page, changes),
        };
        if wire::cursor(&page)? == self.latest.cursor {
            return Ok(None);
        }
        self.latest = Arc::new(Latest::new(page, changes)?);
        Ok(Some(revisions.publish(self.latest.clone())))
    }
}

pub(crate) struct Peer {
    slot: Arc<Slot>,
    /// The page current at the join, until the first delivery.
    joined: Option<Arc<Latest>>,
    dirty: DeliveryCursor<()>,
    revisions: DeliveryCursor<Arc<Latest>>,
    /// A revision arrived since the last poll.
    owed: Arc<AtomicBool>,
}

pub(crate) struct Delivery {
    pub frame: Encoded,
    pub reset: Encoded,
}

impl Peer {
    fn join(slot: Arc<Slot>, reactor: &Arc<Alarm>) -> Result<Self, Error> {
        let held = slot.state.lock().map_err(|_| Error::Transport)?;
        let state = held.as_ref().ok_or(Error::Unauthorized)?;
        // The lock holds off publication, so no revision can fall between
        // the joined page and the cursor.
        let joined = Some(state.latest.clone());
        let (dirty, revisions) = (slot.dirty.cursor(), slot.revisions.cursor());
        drop(held);
        let wake = reactor.clone();
        dirty
            .listen(move || wake.publish(()).notify())
            .map_err(|_| Error::Transport)?;
        let owed = Arc::new(AtomicBool::new(false));
        let (flag, wake) = (owed.clone(), reactor.clone());
        revisions
            .listen(move || {
                flag.store(true, Ordering::Release);
                wake.publish(()).notify();
            })
            .map_err(|_| Error::Transport)?;
        Ok(Self {
            slot,
            joined,
            dirty,
            revisions,
            owed,
        })
    }

    pub fn slot(&self) -> &Arc<Slot> {
        &self.slot
    }

    pub fn until(&self, now: i64) -> Option<i64> {
        if self.owed.load(Ordering::Acquire) {
            return Some(now);
        }
        let held = self.slot.state.lock().ok()?;
        let state = held.as_ref()?;
        state
            .source
            .wake_deadline()
            .into_iter()
            .chain(state.boundary)
            .min()
    }

    pub fn poll(&mut self, now: i64, resume: Option<&str>) -> Result<Option<Delivery>, Error> {
        // Rearm before evaluating, so a later change wakes the reactor again.
        self.dirty.changed().map_err(|_| Error::Transport)?;
        let mut held = self.slot.state.lock().map_err(|_| Error::Transport)?;
        let state = held.as_mut().ok_or(Error::Unauthorized)?;
        if state.boundary.is_some_and(|at| now >= at) {
            return Err(Error::Unauthorized);
        }
        match state.refresh(&self.slot.revisions) {
            Ok(published) => {
                drop(held);
                if let Some(wakes) = published {
                    wakes.notify();
                }
            }
            Err(e) => {
                let retired = held.take();
                drop(held);
                drop(retired);
                self.slot.dirty.publish(()).notify();
                return Err(e);
            }
        }
        self.delivery(resume)
    }

    fn delivery(&mut self, resume: Option<&str>) -> Result<Option<Delivery>, Error> {
        // A revision published after this store is read below or raises it again.
        self.owed.store(false, Ordering::Release);
        let mut lagged = false;
        let mut items = loop {
            match self.revisions.poll().map_err(|_| Error::Transport)? {
                (items, 0) => break items,
                (_, _missed) => lagged = true,
            }
        };
        let joined = self.joined.take();
        let next = joined.is_none() && !lagged && items.len() == 1;
        let Some(current) = items.pop().map(|item| item.as_ref().clone()).or(joined) else {
            return Ok(None);
        };
        let frame = if resume == Some(&current.cursor) {
            Encoded::new(&WorthFrame::UpToDate {
                cursor: current.cursor.clone(),
            })?
        } else if next && let Some(delta) = &current.delta {
            delta.clone()
        } else {
            current.reset.clone()
        };
        Ok(Some(Delivery {
            frame,
            reset: current.reset.clone(),
        }))
    }
}
