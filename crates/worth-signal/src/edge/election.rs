//! Who leads each key, who waits for whom, and which waits could never end.
//!
//! A flight is one leader's work on one key. It ends when its leader's
//! [`Leading`] drops, whether an outcome was left first or not, so a leader
//! that unwinds wakes its waiters exactly as one that lands.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

use crate::Error;
use std::time::Duration;
use worth_exec::{CancellationToken, Notification};

/// The flights in progress and the workers waiting threads handed work to.
pub struct Election<K, V, W> {
    flights: BTreeMap<K, Flight<V, W>>,
    /// Each entered worker with the lineage it works for, in entry order.
    entered: Vec<(W, Lineage<W>)>,
    /// Orders elections and forks, so a worker holds up only what its
    /// parent began before handing out the work.
    clock: u64,
}

struct Flight<V, W> {
    leader: W,
    since: u64,
    landing: Landing<V>,
    waiters: Vec<W>,
}

impl<V, W> Flight<V, W> {
    fn has_ended(&self) -> bool {
        self.landing.ended.notified()
    }
}

/// The lead of one flight. Dropping it ends the flight.
pub struct Leading {
    ended: Arc<Notification>,
}

impl Drop for Leading {
    fn drop(&mut self) {
        self.ended.notify();
    }
}

/// Where a flight will land. Holding one keeps nothing from landing.
#[must_use = "a waiter that does not wait should not have joined"]
pub struct Landing<V> {
    ended: Arc<Notification>,
    outcome: Arc<OnceLock<V>>,
}

impl<V> Landing<V> {
    pub(super) fn new() -> Self {
        Self {
            ended: Arc::default(),
            outcome: Arc::new(OnceLock::new()),
        }
    }

    pub(super) fn lead(&self) -> Leading {
        Leading {
            ended: self.ended.clone(),
        }
    }

    pub(super) fn share(&self) -> Self {
        Self {
            ended: self.ended.clone(),
            outcome: self.outcome.clone(),
        }
    }
}

impl Landing<()> {
    /// An aged waiter must look again after its attempt ends. The value
    /// that serves depends on its own predicate and the current clock.
    pub fn wait_unless_cancelled(self, cancel: &CancellationToken, timeout: Duration) -> bool {
        self.ended.wait_unless_cancelled(cancel, timeout)
    }
}

/// A cancelled or unwinding waiter must release its wait edge before the
/// worker can be reused. Its caller owns the table lock.
struct Waiting<F: FnMut()>(F);
impl<F: FnMut()> Drop for Waiting<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

impl<V: Clone> Landing<V> {
    /// A one-shot flight has no clock. Its waiter can still abandon it.
    pub fn wait_cancellable(
        &self,
        cancel: &CancellationToken,
        unwait: impl FnMut(),
    ) -> Result<Option<V>, worth_exec::Error> {
        let _edge = Waiting(unwait);
        while !self.ended.wait_unless_cancelled(cancel, Duration::MAX) {
            if let Some(stop) = cancel.stopped() {
                return Err(stop);
            }
        }
        Ok(self.outcome.get().cloned())
    }

    /// Blocks until the leader lands, and answers with its outcome. `None`
    /// when it left none: join again, and one of the waiters leads. Release
    /// the table first, since the leader needs it to land.
    pub fn wait(self) -> Option<V> {
        self.ended.wait();
        self.outcome.get().cloned()
    }
}

/// A waiter's leave for others to work on its behalf, from the moment it
/// handed the work out.
#[derive(Clone, Copy)]
pub struct Lineage<W> {
    parent: W,
    since: u64,
}

/// A caller's place in a flight.
pub enum Seat<V> {
    Lead(Leading),
    Wait(Landing<V>),
}

impl<K: Ord + Clone, V, W: Copy + Eq> Election<K, V, W> {
    pub fn new() -> Self {
        Self {
            flights: BTreeMap::new(),
            entered: Vec::new(),
            clock: 0,
        }
    }

    pub fn join(&mut self, key: &K, caller: W) -> Result<Seat<V>, Error> {
        if self.live(key).is_some() {
            if self.waits_for(key, caller) {
                return Err(Error::WaitCycle);
            }
            if let Some(flight) = self.flights.get_mut(key) {
                flight.waiters.push(caller);
                return Ok(Seat::Wait(flight.landing.share()));
            }
        }
        let landing = Landing::new();
        let leading = landing.lead();
        let flight = Flight {
            leader: caller,
            since: self.tick(),
            landing,
            waiters: Vec::new(),
        };
        self.flights.insert(key.clone(), flight);
        Ok(Seat::Lead(leading))
    }

    pub fn unwait(&mut self, key: &K, caller: W, landing: &Landing<V>) {
        if let Some(flight) = self.flights.get_mut(key) {
            let same = Arc::ptr_eq(&flight.landing.ended, &landing.ended);
            if let Some(index) = flight
                .waiters
                .iter()
                .position(|w| crate::kernel::unwait(same, *w == caller))
            {
                flight.waiters.swap_remove(index);
            }
        }
    }

    /// Ends `leading`'s flight on `key`, unless `key` is led by another.
    pub fn land(&mut self, key: &K, leading: Leading, outcome: Option<V>) {
        let flight = self.flights.get(key);
        if flight.is_some_and(|flight| Arc::ptr_eq(&flight.landing.ended, &leading.ended))
            && let Some(flight) = self.flights.remove(key)
            && let Some(outcome) = outcome
        {
            let _first = flight.landing.outcome.set(outcome);
        }
        // Its waiters wake here, once the outcome is theirs to read.
        drop(leading);
    }

    pub fn fork(&mut self, parent: W) -> Lineage<W> {
        let since = self.tick();
        Lineage { parent, since }
    }

    pub fn enter(&mut self, worker: W, lineage: Lineage<W>) {
        self.entered.push((worker, lineage));
    }

    pub fn leave(&mut self, worker: W) {
        if let Some(latest) = self.entered.iter().rposition(|(w, _)| *w == worker) {
            self.entered.remove(latest);
        }
    }

    fn tick(&mut self) -> u64 {
        self.clock = self.clock.saturating_add(1);
        self.clock
    }

    /// The flight on `key` still in progress. One whose leader dropped its
    /// lead has ended, though nothing removed it.
    fn live(&self, key: &K) -> Option<&Flight<V, W>> {
        self.flights.get(key).filter(|flight| !flight.has_ended())
    }

    /// Whether the flight on `key` cannot land until `caller` goes on, a
    /// flight `caller` leads itself included.
    fn waits_for(&self, key: &K, caller: W) -> bool {
        let (mut reached, mut next) = (BTreeSet::new(), vec![key]);
        while let Some(key) = next.pop() {
            let Some(flight) = self.live(key).filter(|_| reached.insert(key)) else {
                continue;
            };
            if self.holds_up(caller, flight) {
                return true;
            }
            let blocking = self.flights.iter().filter(|(_, other)| {
                let mut waiters = other.waiters.iter();
                !other.has_ended() && waiters.any(|waiter| self.holds_up(*waiter, flight))
            });
            next.extend(blocking.map(|(key, _)| key));
        }
        false
    }

    /// Whether `flight` lands only after `worker` goes on: it leads the
    /// flight, or works for a leader that handed out the work meanwhile.
    /// What a parent began after handing it out is another worker's.
    fn holds_up(&self, worker: W, flight: &Flight<V, W>) -> bool {
        let (mut worker, mut until) = (worker, u64::MAX);
        loop {
            if flight.leader == worker && flight.since < until {
                return true;
            }
            // Each step goes to an earlier hand-out, so the walk ends.
            let entered = self.entered.iter().rev();
            let mut lineages = entered.filter(|(w, _)| *w == worker).map(|(_, l)| *l);
            let Some(lineage) = lineages.find(|lineage| lineage.since < until) else {
                return false;
            };
            (worker, until) = (lineage.parent, lineage.since);
        }
    }
}
