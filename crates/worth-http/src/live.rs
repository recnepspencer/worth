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
use std::sync::{Arc, Mutex, Weak};
use worth_query_decl::lowering::ProgramScope;
use worth_query_decl::{EntityId, PurposeId, Timestamp};
use worth_query_host::{BranchId, LiveStreamController, Session};
use worth_signal::{DeliveryCursor, SharedWindow, Wakes};

/// Publications that carry no value. A listener acts once, then hears
/// nothing more until its cursor catches up.
pub(crate) type Alarm = SharedWindow<()>;

// Grants bound to a purpose open rights only under it, so one principal acting
// for two purposes is two audiences.
type Audience = (BranchId, EntityId, Option<PurposeId>);
// A route can add a different codec, group or pace to a declared query.
type Projection = (&'static str, &'static str);
type Key = (Audience, Projection, Vec<u8>);

pub(crate) struct Streams<P: ProgramScope> {
    audiences: BTreeMap<Audience, Weak<LiveStreamController<P>>>,
    slots: BTreeMap<Key, Weak<Slot>>,
}

impl<P: ProgramScope> Default for Streams<P> {
    fn default() -> Self {
        Self {
            audiences: BTreeMap::new(),
            slots: BTreeMap::new(),
        }
    }
}

impl<P: ProgramScope> Streams<P> {
    pub(crate) fn join(
        &mut self,
        session: Session<P>,
        projection: Projection,
        params: &Value,
        reactor: &Arc<Alarm>,
        validator: impl FnOnce(Session<P>) -> Box<Validator>,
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
            let Change::Page(page, _, next) = first else {
                return Err(Error::Busy);
            };
            let validator = validator(session);
            let cursor = validator(&page, next.as_ref())?;
            let slot = Arc::new(Slot {
                dirty,
                // Only a peer one revision behind is sent a sparse change.
                revisions: SharedWindow::new(NonZeroUsize::MIN),
                state: Mutex::new(Some(State {
                    source,
                    boundary,
                    latest: Latest::new(page, None, cursor)?,
                    validator,
                    reactors: Vec::new(),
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
    /// Raised when the source changes, a revision is published or the
    /// stream is withdrawn.
    dirty: Arc<Alarm>,
    revisions: SharedWindow<Latest>,
    state: Mutex<Option<State>>,
}

impl Slot {
    /// When the audience's authority next changes. This is independent of
    /// the next debounce or evaluation deadline.
    pub fn boundary(&self) -> Option<Timestamp> {
        self.state.lock().ok()?.as_ref()?.boundary
    }

    pub fn authorized(&self, now: Timestamp) -> bool {
        self.boundary().is_none_or(|at| !at.is_expired_at(now)) && self.continuous()
    }

    fn continuous(&self) -> bool {
        self.state.lock().is_ok_and(|held| {
            held.as_ref()
                .is_some_and(|state| matches!(state.source.is_continuous(), Ok(true)))
        })
    }
}

type Validator = dyn Fn(&Value, Option<&worth_query_host::Cursor>) -> Result<String, Error> + Send;
struct State {
    validator: Box<Validator>,
    source: Source,
    boundary: Option<Timestamp>,
    latest: Latest,
    /// One cursor for each reactor with peers here, however many they are.
    reactors: Vec<(Weak<Alarm>, DeliveryCursor<()>)>,
}

#[derive(Clone)]
struct Latest {
    cursor: String,
    reset: Encoded,
    delta: Option<Encoded>,
}

impl Latest {
    fn new(page: Value, delta: Option<Vec<Value>>, cursor: String) -> Result<Self, Error> {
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
    fn attach(&mut self, dirty: &Alarm, reactor: &Arc<Alarm>) -> Result<(), Error> {
        self.reactors.retain(|(held, _)| held.strong_count() > 0);
        let wake = Arc::downgrade(reactor);
        if self.reactors.iter().any(|(held, _)| held.ptr_eq(&wake)) {
            return Ok(());
        }
        let (cursor, held) = (dirty.cursor(), wake.clone());
        cursor
            .listen(move || {
                if let Some(reactor) = wake.upgrade() {
                    reactor.publish(()).notify();
                }
            })
            .map_err(|_| Error::Transport)?;
        self.reactors.push((held, cursor));
        Ok(())
    }

    /// A cursor that already fired has woken its reactor, so any peer may
    /// rearm every reactor before it evaluates.
    fn rearm(&self) -> Result<(), Error> {
        for (_, dirty) in &self.reactors {
            dirty.changed().map_err(|_| Error::Transport)?;
        }
        Ok(())
    }

    fn refresh(&mut self, slot: &Slot) -> Result<Option<Wakes>, Error> {
        let (change, boundary) = self.source.evaluate()?;
        self.boundary = boundary;
        let (page, changes, next) = match change {
            // Recorded reads have no graph timer. Notify after releasing the slot.
            Change::Retry => return Ok(Some(slot.dirty.publish(()))),
            // The reactor observes paced listing retries through the fence.
            Change::Pending | Change::Quiet => return Ok(None),
            Change::Page(page, changes, next) => (page, changes, next),
        };
        let cursor = (self.validator)(&page, next.as_ref())?;
        if cursor == self.latest.cursor {
            return Ok(None);
        }
        self.latest = Latest::new(page, changes, cursor)?;
        // Peers hold no listener of their own. Their reactors are woken.
        slot.revisions.publish(self.latest.clone()).notify();
        Ok(Some(slot.dirty.publish(())))
    }
}

pub(crate) struct Peer {
    slot: Arc<Slot>,
    /// The page current at the join, until the first delivery.
    joined: Option<Box<Latest>>,
    revisions: DeliveryCursor<Latest>,
}

pub(crate) struct Delivery {
    pub frame: Encoded,
    pub reset: Encoded,
}

impl Peer {
    fn join(slot: Arc<Slot>, reactor: &Arc<Alarm>) -> Result<Self, Error> {
        let mut held = slot.state.lock().map_err(|_| Error::Transport)?;
        let state = held.as_mut().ok_or(Error::Unauthorized)?;
        state.attach(&slot.dirty, reactor)?;
        // The lock holds off publication, so no revision can fall between
        // the joined page and the cursor.
        let joined = Some(Box::new(state.latest.clone()));
        let revisions = slot.revisions.cursor();
        drop(held);
        Ok(Self {
            slot,
            joined,
            revisions,
        })
    }

    pub fn slot(&self) -> &Arc<Slot> {
        &self.slot
    }

    pub fn until(&self, now: Timestamp) -> Option<Timestamp> {
        if self.revisions.pending() {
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

    pub fn poll(
        &mut self,
        now: Timestamp,
        resume: Option<&str>,
    ) -> Result<Option<Delivery>, Error> {
        let mut held = self.slot.state.lock().map_err(|_| Error::Transport)?;
        let state = held.as_mut().ok_or(Error::Unauthorized)?;
        if state.boundary.is_some_and(|at| at.is_expired_at(now)) {
            return Err(Error::Unauthorized);
        }
        // Rearm before evaluating, so a later change wakes the reactor again.
        state.rearm()?;
        match state.refresh(&self.slot) {
            Ok(published) => {
                drop(held);
                if let Some(wakes) = published {
                    wakes.notify();
                }
            }
            Err(e) => {
                let retired = held.take();
                drop(held);
                // The retired state still holds every reactor's cursor.
                self.slot.dirty.publish(()).notify();
                drop(retired);
                return Err(e);
            }
        }
        self.delivery(resume)
    }

    fn delivery(&mut self, resume: Option<&str>) -> Result<Option<Delivery>, Error> {
        let mut lagged = false;
        let mut items = loop {
            match self.revisions.poll().map_err(|_| Error::Transport)? {
                (items, 0) => break items,
                (_, _missed) => lagged = true,
            }
        };
        let joined = self.joined.take();
        let next = joined.is_none() && !lagged && items.len() == 1;
        let newest = items.pop();
        let Some(current) = newest.as_deref().or(joined.as_deref()) else {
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
