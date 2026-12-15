//! One fetch per key for every caller that needs it. One async node per
//! key owns the fetch: the caller whose look starts its attempt leads it,
//! every other caller waits for that attempt or is served the value
//! already held. The node is deferred `.at` the instant its value ages
//! out, so a refresh starts only when a caller moves the clock there.
//!
//! The table is a pure state machine: it never blocks and holds no lock.
//! A blocking wrapper waits between looks and completes for a leader that
//! is gone.

use std::collections::BTreeMap;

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
    Wait,
    /// The value held does not satisfy the caller, and the cooldown keeps
    /// it from fetching again yet.
    Unsatisfied,
    /// No value is held and no fetch runs.
    Unavailable,
}

/// The attempt a caller leads. Complete it exactly once, as failed if the
/// fetch never finished, or every later caller waits on a leader that is
/// gone.
pub struct FlightTicket<K> {
    key: K,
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
    leading: bool,
}

/// Each key's flight. Values and keys are the caller's; the table only
/// decides who fetches, who waits and what is served.
pub struct FlightTable<K, V: GraphValue> {
    policy: FlightPolicy,
    flights: BTreeMap<K, Flight<V>>,
}

impl<K: Ord + Clone, V: GraphValue> FlightTable<K, V> {
    pub fn new(policy: FlightPolicy) -> Self {
        Self {
            policy,
            flights: BTreeMap::new(),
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
        if !self.flights.contains_key(key) {
            let flight = Flight::new(now, &self.policy)?;
            self.flights.insert(key.clone(), flight);
        }
        let flight = self.flights.get_mut(key).ok_or(Error::AttemptExhausted)?;
        let look = flight.look(now, self.policy.cooldown, satisfies)?;
        Ok(keyed(look, key))
    }

    /// Ends the attempt `ticket` leads with what it fetched, `None` if the
    /// fetch failed. A success defers the next fetch until the value ages
    /// out, a max age after the attempt began.
    pub fn complete(&mut self, ticket: FlightTicket<K>, fetched: Option<V>) -> Result<(), Error> {
        let node = ticket.request;
        let flight = self.flights.get_mut(&ticket.key);
        let flight = flight.ok_or(Error::UnknownNode { node })?;
        flight.leading = false;
        let fetched = fetched.map(Slot::Fetched);
        let succeeded = fetched.is_some();
        let completion = fetched.map_or(Completion::Failed, Completion::Succeeded);
        let mut batch = Batch::new();
        batch.complete(node, ticket.token, completion);
        flight.graph.commit_and_settle(batch)?;
        if succeeded {
            let from = ticket.started.max(flight.graph.clock()).get();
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
            leading: false,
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
        if started.is_none() && !self.leading && cooled && stuck {
            let mut batch = Batch::new();
            batch.set(self.due, Slot::Due(now));
            started = self::started(&self.graph.commit_and_settle(batch)?);
        }
        if let Some(token) = started {
            self.leading = true;
            self.attempted_at = Some(now);
            let request = self.request;
            return Ok(FlightLook::Lead(FlightTicket {
                key: (),
                request,
                token,
                started: now,
            }));
        }
        Ok(match held {
            Some(value) if satisfies(&value) => FlightLook::Ready(value),
            Some(_) | None if self.leading => FlightLook::Wait,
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
            request: ticket.request,
            token: ticket.token,
            started: ticket.started,
        }),
        FlightLook::Ready(value) => FlightLook::Ready(value),
        FlightLook::Wait => FlightLook::Wait,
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
