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
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, Weak,
};
use worth_query_decl::WorthQuery;
use worth_query_host::{
    BranchId, DisclosureFingerprint, EntityId, Live, LiveDelivery, LiveStreamController, Session,
};

type Audience = (BranchId, EntityId);
// A route can add a different codec, group or pace to a declared query.
type Projection = (&'static str, &'static str);
// The final key component is the slot's current adopted posture.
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
        let audience = (session.branch()?, session.principal());
        let posture = session.pin()?.disclosure_fingerprint()?;
        let key = (audience, projection, wire::canonical(params)?);
        self.slots.retain(|_, s| s.strong_count() > 0);
        self.audiences.retain(|_, s| s.strong_count() > 0);
        let slot = if let Some(slot) = self
            .slots
            .get(&key)
            .and_then(Weak::upgrade)
            .filter(|slot| slot.posture() == Some(posture))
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
                until: boundary,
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
    dirty: AtomicBool,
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

    fn wake(&self) {
        self.dirty.store(true, Ordering::Release);
        if let Ok(all) = self.reactors.lock() {
            for w in all.iter().filter_map(Weak::upgrade) {
                drop(w.wake());
            }
        }
    }
}

type Evaluation = Result<(Change, Option<i64>), Error>;
pub(crate) struct Source {
    poll: Box<dyn FnMut() -> Evaluation + Send>,
    fence: LiveDelivery,
}

struct Handle<P, Q: WorthQuery, F>(Live<P, Q, F>);

impl<P, Q: WorthQuery, F> Drop for Handle<P, Q, F> {
    fn drop(&mut self) {
        self.0.close();
    }
}

impl Source {
    pub fn new<P: 'static, Q: WorthQuery, F: 'static>(
        controller: Arc<LiveStreamController<P>>,
        live: Live<P, Q, F>,
        signal: Arc<Signal>,
        mut evaluate: impl FnMut(&mut Live<P, Q, F>) -> Result<Change, Error> + Send + 'static,
    ) -> Result<Self, Error>
    where
        Live<P, Q, F>: Send,
    {
        live.on_dirty(move || signal.wake())?;
        let fence = live.delivery()?;
        let mut handle = Handle(live);
        Ok(Self {
            fence,
            poll: Box::new(move || {
                // Keep the audience available for other projections.
                let _keep = &controller;
                let live = &mut handle.0;
                let change = evaluate(live)?;
                let boundary = live.next_posture_boundary()?.map(|t| t.unix_micros());
                Ok((change, boundary))
            }),
        })
    }

    fn evaluate(&mut self) -> Evaluation {
        self.fence.posture()?.ok_or(Error::Unauthorized)?;
        let update = (self.poll)()?;
        self.fence.posture()?.ok_or(Error::Unauthorized)?;
        Ok(update)
    }
}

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
        held.as_ref()?.source.fence.posture().ok()?
    }
}

struct State {
    source: Source,
    rev: u64,
    until: Option<i64>,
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
        let (change, boundary) = self.source.evaluate()?;
        self.until = boundary;
        match change {
            Change::Quiet => {}
            Change::Pending(until) => {
                let at = i64::try_from(until.get()).unwrap_or(i64::MAX);
                self.until = Some(boundary.map_or(at, |b| b.min(at)));
            }
            Change::Page(page, changes) => {
                if wire::cursor(&page)? != self.latest.cursor {
                    self.latest = Latest::new(page, changes)?;
                    self.rev += 1;
                }
            }
        }
        Ok(())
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
        self.slot.state.lock().ok()?.as_ref()?.until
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
        if (self.slot.signal.dirty.swap(false, Ordering::AcqRel)
            || state.until.is_some_and(|at| now >= at))
            && let Err(e) = state.refresh()
        {
            *held = None;
            self.slot.signal.wake();
            return Err(e);
        }
        if self.seen == state.rev {
            return Ok(None);
        }
        let current = &state.latest;
        let frame = if resume == Some(&current.cursor) {
            Encoded::new(&WorthFrame::UpToDate {
                cursor: current.cursor.clone(),
            })?
        } else if self.seen + 1 == state.rev
            && let Some(delta) = &current.delta
        {
            delta.clone()
        } else {
            current.reset.clone()
        };
        self.seen = state.rev;
        Ok(Some(Delivery {
            frame,
            reset: current.reset.clone(),
        }))
    }
}
