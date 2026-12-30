//! One flight per key for every caller that needs it: one caller leads,
//! the rest wait for it.
//!
//! [`FlightTable`] keeps values that age: one async node per key owns the
//! fetch, the caller whose look starts its attempt leads it, and every other
//! caller waits for that attempt or is served the value already held. The
//! node is deferred `.at` the instant its value ages out, so a refresh starts
//! only when a caller moves the clock there.
//!
//! [`OnceFlightTable`] runs one-shot flights: a flight ends when its leader
//! lands and nothing is held after it. A caller whose wait could never end is
//! refused before it waits.
//!
//! Both tables are pure state machines: they never block and hold no lock.
//! A blocking wrapper waits between looks, or on the [`Landing`] it was
//! handed, with the table released.

use std::collections::BTreeMap;

use super::election::{Election, Landing, Leading, Lineage, Seat};
use super::EdgeGraph;
use crate::graph::{
    AsyncPolicy, Batch, Command, Completion, CompletionToken, GraphValue, NodeId, RetryPolicy,
    Serving, SettleReport, Signal,
};
use crate::{Error, Tick, TickSpan};

// v2-guard: plain-data
/// How an aged flight fetches, and how long what it fetched serves.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FlightPolicy {
    /// Retries and backoff of a fetch.
    pub retry: RetryPolicy,
    /// How long a fetched value serves before a refresh is due.
    pub max_age: TickSpan,
    /// How long past its max age a value still serves while its refresh
    /// runs or backs off.
    pub stale: TickSpan,
    /// How long after a fetch began a caller the held value does not
    /// satisfy, or one finding the fetches failed, may begin the next, so
    /// a forged request cannot drive a fetch per call.
    pub cooldown: TickSpan,
}

/// What a caller of [`FlightTable`] does after a look.
pub enum FlightLook<K, V> {
    /// A value that satisfies the caller.
    Ready(V),
    /// The caller leads the attempt: it fetches, then completes the ticket.
    Lead(FlightTicket<K>),
    /// Another caller leads: wait for it to complete, then look again.
    Wait(Landing<()>),
    /// The value held does not satisfy the caller, and the cooldown keeps
    /// it from fetching again yet.
    Unsatisfied,
    /// No value is held and no fetch runs.
    Unavailable,
}

/// What a caller of [`OnceFlightTable`] does after it joined a flight.
pub enum Joined<K, V> {
    /// The caller leads: it does the work, then lands the ticket.
    Lead(OnceFlightTicket<K>),
    /// Another caller leads: release the table, then wait for it to land.
    Wait(Landing<V>),
}

/// The aged flight attempt a caller leads.
///
/// Complete it exactly once, as failed if the fetch never finished, or every
/// later caller waits on a leader that is gone.
pub struct FlightTicket<K> {
    key: K,
    attempt: Attempt,
}

impl<K> FlightTicket<K> {
    /// The key whose flight this ticket leads.
    pub fn key(&self) -> &K {
        &self.key
    }
}

/// The one-shot flight a caller leads.
///
/// Dropped before it lands, as when its leader unwinds, it lands nothing: its
/// waiters wake and one of them leads.
pub struct OnceFlightTicket<K> {
    key: K,
    leading: Leading,
}

impl<K> OnceFlightTicket<K> {
    /// The key whose flight this ticket leads.
    pub fn key(&self) -> &K {
        &self.key
    }
}

/// One try of an aged flight's fetch.
struct Attempt {
    _leading: Leading,
    request: NodeId,
    token: CompletionToken,
    started: Tick,
}

#[derive(Clone, Debug, PartialEq)]
enum Slot<V> {
    /// When the next fetch may start.
    Due(Tick),
    Fetched(V),
}

struct Flight<V: GraphValue> {
    graph: EdgeGraph<Slot<V>>,
    due: NodeId,
    request: NodeId,
    /// When the latest fetch began.
    attempted_at: Option<Tick>,
    landing: Landing<()>,
}

/// One-shot keyed flights: each flight ends when its leader lands, and
/// waits that would form a cycle are refused before anyone waits.
pub struct OnceFlightTable<K, V, W> {
    flights: Election<K, V, W>,
}

impl<K: Ord + Clone, V: Clone, W: Copy + Eq> Default for OnceFlightTable<K, V, W> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Ord + Clone, V: Clone, W: Copy + Eq> OnceFlightTable<K, V, W> {
    /// An empty table whose flights end when they land.
    pub fn new() -> Self {
        Self {
            flights: Election::new(),
        }
    }

    /// Joins `key`'s flight as `waiter`, leading it when nobody does. A wait
    /// that could never end, because the leader itself waits for `waiter`,
    /// is refused as [`Error::WaitCycle`] before anyone waits.
    pub fn join(&mut self, key: &K, waiter: W) -> Result<Joined<K, V>, Error> {
        Ok(match self.flights.join(key, waiter)? {
            Seat::Lead(leading) => Joined::Lead(OnceFlightTicket {
                key: key.clone(),
                leading,
            }),
            Seat::Wait(landing) => Joined::Wait(landing),
        })
    }

    /// Remove just this wait edge. A late departure cannot disturb a new
    /// flight for the same key.
    pub fn unwait(&mut self, key: &K, waiter: W, landing: &Landing<V>) {
        self.flights.unwait(key, waiter, landing);
    }

    /// Ends the flight `ticket` leads: every waiter wakes with `outcome`,
    /// and with `None` tries again.
    pub fn land(&mut self, ticket: OnceFlightTicket<K>, outcome: Option<V>) {
        self.flights.land(&ticket.key, ticket.leading, outcome);
    }

    /// Notes that `parent` is about to wait for work it hands to others, and
    /// only for those that [`enter`](Self::enter) through the answer.
    pub fn fork(&mut self, parent: W) -> Lineage<W> {
        self.flights.fork(parent)
    }

    /// Counts every wait of `worker` as a wait of `lineage`'s parent until
    /// the matching [`leave`](Self::leave).
    pub fn enter(&mut self, worker: W, lineage: Lineage<W>) {
        self.flights.enter(worker, lineage);
    }

    /// Ends the latest [`enter`](Self::enter) of `worker`.
    pub fn leave(&mut self, worker: W) {
        self.flights.leave(worker);
    }
}

/// Aged keyed flights: values serve until a max age, refresh, retry and cool
/// down on the caller's clock.
pub struct FlightTable<K, V: GraphValue> {
    policy: FlightPolicy,
    by_key: BTreeMap<K, Flight<V>>,
}

impl<K: Ord + Clone, V: GraphValue> FlightTable<K, V> {
    pub fn new(policy: FlightPolicy) -> Self {
        Self {
            policy,
            by_key: BTreeMap::new(),
        }
    }

    /// Looks at `key` at `now`. A value is fetched when none is held, when
    /// the one held has aged out, and when it fails `satisfies` or the
    /// fetches failed and the last fetch is a cooldown old.
    pub fn look(
        &mut self,
        key: &K,
        now: Tick,
        satisfies: &dyn Fn(&V) -> bool,
    ) -> Result<FlightLook<K, V>, Error> {
        if !self.by_key.contains_key(key) {
            self.by_key
                .insert(key.clone(), Flight::new(now, &self.policy)?);
        }
        let flight = self.by_key.get_mut(key).ok_or(Error::AttemptExhausted)?;
        let look = flight.look(now, self.policy.cooldown, satisfies)?;
        Ok(keyed(look, key))
    }

    /// Ends the attempt `ticket` leads with what it fetched, `None` if the
    /// fetch failed. A success defers the next fetch until the value ages
    /// out, a max age after the attempt began.
    pub fn complete(&mut self, ticket: FlightTicket<K>, fetched: Option<V>) -> Result<(), Error> {
        let attempt = ticket.attempt;
        let node = attempt.request;
        let flight = self.by_key.get_mut(&ticket.key);
        let flight = flight.ok_or(Error::UnknownNode { node })?;
        let fetched = fetched.map(Slot::Fetched);
        let succeeded = fetched.is_some();
        let completion = fetched.map_or(Completion::Failed, Completion::Succeeded);
        let mut batch = Batch::new();
        batch.complete(node, attempt.token, completion);
        flight.graph.commit_and_settle(batch)?;
        if succeeded {
            let from = attempt.started.max(flight.graph.clock()).get();
            let next = Tick::new(from.saturating_add(self.policy.max_age.get()));
            let mut batch = Batch::new();
            batch.set(flight.due, Slot::Due(next));
            // A refused deferral leaves the value due now: the next caller
            // refreshes it.
            flight.graph.commit_and_settle(batch)?;
        }
        Ok(())
    }
}

impl<V: GraphValue> Flight<V> {
    fn new(now: Tick, policy: &FlightPolicy) -> Result<Self, Error> {
        // Deferring the next fetch invalidates the request, so a value
        // serves stale from the moment it lands: through its max age, then
        // its stale grace.
        let window = policy.max_age.get().saturating_add(policy.stale.get());
        let fetch = AsyncPolicy {
            retry: policy.retry,
            stale_while_revalidate: TickSpan::new(window),
            ..AsyncPolicy::once()
        };
        let mut graph = EdgeGraph::new();
        let due = graph.add_input(Slot::Due(now))?;
        let request = Signal::request(fetch, move |reads| reads.get(due).cloned());
        let request = request.at(due, |slot| match slot {
            Slot::Due(at) => *at,
            Slot::Fetched(_) => Tick::ZERO,
        });
        let request = graph.add_demanded(request)?;
        Ok(Self {
            graph,
            due,
            request,
            attempted_at: None,
            landing: Landing::new(),
        })
    }

    /// One look at this flight; its ticket names no key yet.
    fn look(
        &mut self,
        now: Tick,
        cooldown: TickSpan,
        satisfies: &dyn Fn(&V) -> bool,
    ) -> Result<FlightLook<(), V>, Error> {
        let mut started = started(&self.graph.advance(now)?);
        // A caller whose clock lags another's sees the flight's time, so
        // attempts and cooldowns are measured on one clock.
        let now = self.graph.clock();
        let (held, failed) = self.serving()?;
        // A cooldown that would end past the last tick never ends.
        let cooled = self
            .attempted_at
            .is_none_or(|at| at.after(cooldown).is_some_and(|end| now >= end));
        let stuck = failed || held.as_ref().is_some_and(|value| !satisfies(value));
        let led = self.graph.is_running(self.request);
        if started.is_none() && !led && cooled && stuck {
            let mut batch = Batch::new();
            batch.set(self.due, Slot::Due(now));
            started = self::started(&self.graph.commit_and_settle(batch)?);
        }
        if let Some(token) = started {
            self.attempted_at = Some(now);
            self.landing = Landing::new();
            return Ok(FlightLook::Lead(FlightTicket {
                key: (),
                attempt: Attempt {
                    _leading: self.landing.lead(),
                    request: self.request,
                    token,
                    started: now,
                },
            }));
        }
        Ok(match held {
            Some(value) if satisfies(&value) => FlightLook::Ready(value),
            Some(_) | None if led => FlightLook::Wait(self.landing.share()),
            Some(_) => FlightLook::Unsatisfied,
            None => FlightLook::Unavailable,
        })
    }

    /// What the request serves, fresh or stale, and whether its fetches
    /// failed.
    fn serving(&self) -> Result<(Option<V>, bool), Error> {
        Ok(match self.graph.serving(self.request)? {
            Serving::Ready(Slot::Fetched(value))
            | Serving::StaleWhileRevalidating(Slot::Fetched(value)) => (Some(value.clone()), false),
            Serving::Failed => (None, true),
            Serving::Loading
            | Serving::Ready(Slot::Due(_))
            | Serving::StaleWhileRevalidating(Slot::Due(_)) => (None, false),
        })
    }
}

/// `look`, its ticket naming `key`.
fn keyed<K: Clone, V>(look: FlightLook<(), V>, key: &K) -> FlightLook<K, V> {
    match look {
        FlightLook::Lead(ticket) => FlightLook::Lead(FlightTicket {
            key: key.clone(),
            attempt: ticket.attempt,
        }),
        FlightLook::Ready(value) => FlightLook::Ready(value),
        FlightLook::Wait(landing) => FlightLook::Wait(landing),
        FlightLook::Unsatisfied => FlightLook::Unsatisfied,
        FlightLook::Unavailable => FlightLook::Unavailable,
    }
}

/// The attempt a settlement started, if any.
fn started<V>(report: &SettleReport<V>) -> Option<CompletionToken> {
    report.commands().iter().find_map(|command| match command {
        Command::Start { token, .. } => Some(token.clone()),
        Command::Cancel { .. } => None,
    })
}
