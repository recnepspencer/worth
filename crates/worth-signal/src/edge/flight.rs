//! One flight per key for every caller that needs it: one caller leads,
//! the rest wait for it. What a landing leaves behind is the table's mode.
//!
//! Under [`Aged`], one async node per key owns the fetch: the caller whose
//! look starts its attempt leads it, every other caller waits for that
//! attempt or is served the value already held. The node is deferred `.at`
//! the instant its value ages out, so a refresh starts only when a caller
//! moves the clock there.
//!
//! Under [`Once`], a flight ends when its leader lands and nothing is held
//! after it. A caller whose wait could never end is refused before it waits.
//!
//! The table is a pure state machine: it never blocks and holds no lock.
//! A blocking wrapper waits between looks, or on the [`Landing`] it was
//! handed, with the table released.

use std::collections::BTreeMap;
use std::marker::PhantomData;

use super::election::{Election, Landing, Leading, Lineage, Seat};
use super::EdgeGraph;
use crate::graph::{
    AsyncPolicy, Batch, Command, Completion, CompletionToken, GraphValue, NodeId, RetryPolicy,
    Serving, SettleReport, Signal,
};
use crate::{Error, Tick, TickSpan};

// v2-guard: plain-data
/// How a flight fetches, and how long what it fetched serves.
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

/// What a caller does after a look.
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

/// What a caller of a [`Once`] table does after it joined a flight.
pub enum Joined<K, V> {
    /// The caller leads: it does the work, then lands the ticket.
    Lead(FlightTicket<K>),
    /// Another caller leads: release the table, then wait for it to land.
    Wait(Landing<V>),
}

/// The flight a caller leads.
///
/// Complete an [`Aged`] ticket exactly once, as failed if the fetch never
/// finished, or every later caller waits on a leader that is gone. A
/// [`Once`] ticket dropped before it lands, as when its leader unwinds,
/// lands nothing: its waiters wake and one of them leads.
pub struct FlightTicket<K> {
    key: K,
    claim: Claim,
}

impl<K> FlightTicket<K> {
    /// The key whose flight this ticket leads.
    pub fn key(&self) -> &K {
        &self.key
    }
}

/// What a ticket leads, by the mode of the table that issued it.
enum Claim {
    Attempt(Attempt),
    Leading(Leading),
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

/// Values age: they serve until a max age, refresh, retry and cool down on
/// the caller's clock.
pub struct Aged;

/// A flight ends when its leader lands. `W` names who waits: a thread, for
/// callers that block.
pub struct Once<W>(PhantomData<W>);

/// What a table keeps under each mode. Only the two modes here implement
/// it, and no caller can name it.
// v2-guard: law-trait
pub trait Mode<K, V> {
    type Flights;
}

impl<K, V: GraphValue> Mode<K, V> for Aged {
    type Flights = AgedFlights<K, V>;
}

impl<K, V, W> Mode<K, V> for Once<W> {
    type Flights = Election<K, V, W>;
}

/// The flights of an [`Aged`] table and the policy they share.
pub struct AgedFlights<K, V: GraphValue> {
    policy: FlightPolicy,
    by_key: BTreeMap<K, Flight<V>>,
}

/// Each key's flight. Values and keys are the caller's; the table only
/// decides who leads, who waits and what is served.
pub struct FlightTable<K, V, P: Mode<K, V> = Aged> {
    flights: P::Flights,
}

impl<K: Ord + Clone, V: Clone, W: Copy + Eq> FlightTable<K, V, Once<W>> {
    /// An empty table whose flights end when they land.
    pub fn once() -> Self {
        Self {
            flights: Election::new(),
        }
    }

    /// Joins `key`'s flight as `waiter`, leading it when nobody does. A wait
    /// that could never end, because the leader itself waits for `waiter`,
    /// is refused as [`Error::WaitCycle`] before anyone waits.
    pub fn join(&mut self, key: &K, waiter: W) -> Result<Joined<K, V>, Error> {
        Ok(match self.flights.join(key, waiter)? {
            Seat::Lead(leading) => Joined::Lead(FlightTicket {
                key: key.clone(),
                claim: Claim::Leading(leading),
            }),
            Seat::Wait(landing) => Joined::Wait(landing),
        })
    }

    /// Ends the flight `ticket` leads: every waiter wakes with `outcome`,
    /// and with `None` tries again. A ticket of another table ends nothing
    /// here.
    pub fn land(&mut self, ticket: FlightTicket<K>, outcome: Option<V>) {
        if let Claim::Leading(leading) = ticket.claim {
            self.flights.land(&ticket.key, leading, outcome);
        }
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

impl<K: Ord + Clone, V: GraphValue> FlightTable<K, V> {
    pub fn new(policy: FlightPolicy) -> Self {
        Self {
            flights: AgedFlights {
                policy,
                by_key: BTreeMap::new(),
            },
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
        let AgedFlights { policy, by_key } = &mut self.flights;
        if !by_key.contains_key(key) {
            by_key.insert(key.clone(), Flight::new(now, policy)?);
        }
        let flight = by_key.get_mut(key).ok_or(Error::AttemptExhausted)?;
        let look = flight.look(now, policy.cooldown, satisfies)?;
        Ok(keyed(look, key))
    }

    /// Ends the attempt `ticket` leads with what it fetched, `None` if the
    /// fetch failed. A success defers the next fetch until the value ages
    /// out, a max age after the attempt began.
    pub fn complete(&mut self, ticket: FlightTicket<K>, fetched: Option<V>) -> Result<(), Error> {
        let Claim::Attempt(attempt) = ticket.claim else {
            return Err(Error::ForeignTicket);
        };
        let AgedFlights { policy, by_key } = &mut self.flights;
        let node = attempt.request;
        let flight = by_key.get_mut(&ticket.key);
        let flight = flight.ok_or(Error::UnknownNode { node })?;
        let fetched = fetched.map(Slot::Fetched);
        let succeeded = fetched.is_some();
        let completion = fetched.map_or(Completion::Failed, Completion::Succeeded);
        let mut batch = Batch::new();
        batch.complete(node, attempt.token, completion);
        flight.graph.commit_and_settle(batch)?;
        if succeeded {
            let from = attempt.started.max(flight.graph.clock()).get();
            let next = Tick::new(from.saturating_add(policy.max_age.get()));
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
                claim: Claim::Attempt(Attempt {
                    _leading: self.landing.lead(),
                    request: self.request,
                    token,
                    started: now,
                }),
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
            claim: ticket.claim,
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
