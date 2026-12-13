//! A slot evaluates once per wake, regardless of how many peers consume
//! it. A peer holds a revision, not a copy of the page or a task.
use crate::{
    codec::Change,
    wire::{self, Encoded},
    Error, WorthFrame,
};
use mio::Waker;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};
use worth_query_host::{
    BranchId, DisclosureFingerprint, EntityId, LiveStreamController, PurposeId, Session,
};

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
        waker: &Arc<Waker>,
        open: impl FnOnce(Arc<LiveStreamController<P>>, Arc<Signal>) -> Result<Source, Error>,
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
        let slot = if let Some(slot) = self
            .slots
            .get(&key)
            .and_then(Weak::upgrade)
            .filter(|slot| slot.posture().is_some())
        {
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
            let signal = Arc::new(Signal::default());
            let mut source = open(controller, signal.clone())?;
            let (first, boundary) = source.evaluate()?;
            let Change::Page(page, _) = first else {
                return Err(Error::Busy);
            };
            let state = State {
                source,
                rev: 1,
                latest: Latest::new(page, None)?,
            };
            let slot = Arc::new(Slot {
                boundary,
                signal,
                state: Mutex::new(Some(state)),
            });
            self.slots.insert(key, Arc::downgrade(&slot));
            slot
        };
        slot.signal.attach(waker)?;
        Ok(Peer { slot, seen: 0 })
    }
}

#[derive(Default)]
pub(crate) struct Signal {
    reactors: Mutex<Vec<Weak<Waker>>>,
}

impl Signal {
    fn attach(&self, waker: &Arc<Waker>) -> Result<(), Error> {
        let mut all = self.reactors.lock().map_err(|_| Error::Transport)?;
        all.retain(|w| w.strong_count() > 0);
        if !all
            .iter()
            .filter_map(Weak::upgrade)
            .any(|w| Arc::ptr_eq(&w, waker))
        {
            all.push(Arc::downgrade(waker));
        }
        Ok(())
    }

    pub(crate) fn wake(&self) {
        if let Ok(all) = self.reactors.lock() {
            for w in all.iter().filter_map(Weak::upgrade) {
                drop(w.wake());
            }
        }
    }
}

pub(crate) type Source = crate::LiveSource<Change>;

struct Slot {
    // This authority window outlives a peer while a started packet drains.
    // It is independent of the next debounce or evaluation deadline.
    boundary: Option<i64>,
    signal: Arc<Signal>,
    state: Mutex<Option<State>>,
}

impl Slot {
    fn posture(&self) -> Option<DisclosureFingerprint> {
        let held = self.state.lock().ok()?;
        held.as_ref()?.source.posture().ok()?
    }
}

struct State {
    source: Source,
    rev: u64,
    latest: Latest,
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
    fn refresh(&mut self) -> Result<(), Error> {
        let (page, changes) = match self.source.evaluate()?.0 {
            // The reactor observes the live graph directly through the fence.
            Change::Pending(_wake) => return Ok(()),
            Change::Quiet => return Ok(()),
            Change::Page(page, changes) => (page, changes),
        };
        if wire::cursor(&page)? != self.latest.cursor {
            self.latest = Latest::new(page, changes)?;
            self.rev += 1;
        }
        Ok(())
    }

    fn delivery(&self, seen: &mut u64, resume: Option<&str>) -> Result<Option<Delivery>, Error> {
        if *seen == self.rev {
            return Ok(None);
        }
        let current = &self.latest;
        let frame = if resume == Some(&current.cursor) {
            Encoded::new(&WorthFrame::UpToDate {
                cursor: current.cursor.clone(),
            })?
        } else if *seen + 1 == self.rev
            && let Some(delta) = &current.delta
        {
            delta.clone()
        } else {
            current.reset.clone()
        };
        *seen = self.rev;
        Ok(Some(Delivery {
            frame,
            reset: current.reset.clone(),
        }))
    }
}

#[derive(Clone)]
pub(crate) struct Peer {
    slot: Arc<Slot>,
    seen: u64,
}

pub(crate) struct Delivery {
    pub frame: Encoded,
    pub reset: Encoded,
}

impl Peer {
    pub fn until(&self) -> Option<i64> {
        let held = self.slot.state.lock().ok()?;
        let state = held.as_ref()?;
        if self.seen < state.rev {
            return Some(i64::MIN);
        }
        state
            .source
            .wake_deadline()
            .into_iter()
            .chain(self.boundary())
            .min()
    }

    pub fn boundary(&self) -> Option<i64> {
        self.slot.boundary
    }

    pub fn authorized(&self, now: i64) -> bool {
        self.boundary().is_none_or(|at| now < at) && self.slot.posture().is_some()
    }

    pub fn poll(&mut self, now: i64, resume: Option<&str>) -> Result<Option<Delivery>, Error> {
        let mut held = self.slot.state.lock().map_err(|_| Error::Transport)?;
        let state = held.as_mut().ok_or(Error::Unauthorized)?;
        if self.boundary().is_some_and(|at| now >= at) {
            return Err(Error::Unauthorized);
        }
        let previous = state.rev;
        if let Err(e) = state.refresh() {
            let retired = held.take();
            drop(held);
            drop(retired);
            self.slot.signal.wake();
            return Err(e);
        }
        let delivery = state.delivery(&mut self.seen, resume);
        let advanced = state.rev != previous;
        drop(held);
        if advanced {
            self.slot.signal.wake();
        }
        delivery
    }
}
