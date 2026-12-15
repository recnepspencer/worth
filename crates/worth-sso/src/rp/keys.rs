//! What each external provider publishes, fetched once for every sign-in
//! that needs it. One async node per issuer owns the fetch: the caller
//! whose settlement starts its attempt fetches, every other caller waits
//! for that attempt or is served the keys it already has. The node is
//! deferred `.at` the instant its keys age out, so a refresh starts only
//! when a caller moves the clock there, with no thread of its own.
use super::{ProviderRequest, Transport};
use crate::{wire::json::Json, Error};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use std::{
    collections::BTreeMap,
    num::NonZeroU32,
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::Duration,
};
use worth_query_host::{
    AsyncPolicy, Backoff, Batch, CancellationSource, CancellationToken, Command, CommitSeq,
    Completion, CompletionToken, ExecutionBudget, ExecutionRequestPolicy, Graph, NodeId,
    RecoveryEpoch, RetryLimit, RetryPolicy, Serving, Signal, Stamp, Tick, TickSpan, Timestamp,
    Work,
};

/// How long fetched keys serve before a refresh is due, in microseconds.
const MAX_AGE: u64 = 3_600_000_000;
/// How long after a fetch began a token naming an unknown key, or a
/// caller finding the fetches failed, may begin the next one, so forged
/// key ids cannot drive a fetch per request.
const COOLDOWN: i64 = 60_000_000;
/// How long a waiter sleeps between looks at its leader, and how many.
const LOOK: Duration = Duration::from_millis(50);
const LOOKS: u32 = 600;

/// A provider's signing key.
#[derive(Debug, PartialEq)]
pub(crate) enum Jwk {
    /// An uncompressed P-256 point.
    Es256(Vec<u8>),
    Ed25519(Vec<u8>),
}

/// Where a provider sends users, where it redeems codes, and its keys.
#[derive(Debug, PartialEq)]
pub(crate) struct Published {
    pub authorize: Box<str>,
    pub token: Box<str>,
    pub keys: BTreeMap<String, Jwk>,
}

#[derive(Clone, PartialEq)]
enum Slot {
    /// When the next fetch may start.
    Due(Tick),
    Fetched(Arc<Published>),
}

struct Flight {
    graph: Graph<u64, Slot>,
    due: NodeId,
    request: NodeId,
    seq: u64,
    /// The latest clock the graph was moved to.
    clock: Tick,
    /// When the latest fetch began.
    attempted_at: Option<i64>,
    leading: bool,
}

/// Each issuer's published keys, shared by every sign-in.
pub(crate) struct ProviderKeys {
    transport: Transport,
    flights: Mutex<BTreeMap<Box<str>, Flight>>,
    landed: Condvar,
}

fn work() -> Work {
    Work::new(
        ExecutionRequestPolicy::Serial,
        ExecutionBudget::new(None, None),
        CancellationSource::new().token(),
    )
}

fn unavailable<E>(_: E) -> Error {
    Error::ProviderUnavailable
}

fn tick(at: i64) -> Tick {
    Tick::new(u64::try_from(at).unwrap_or(0))
}

impl Flight {
    fn new(now: Tick) -> Result<Self, Error> {
        let mut graph = Graph::new();
        let due = graph.add_input(Slot::Due(now)).map_err(unavailable)?;
        let span = |micros| TickSpan::new(micros).ok_or(Error::ProviderUnavailable);
        let policy = AsyncPolicy {
            retry: RetryPolicy {
                limit: RetryLimit::Attempts(NonZeroU32::new(3).ok_or(Error::ProviderUnavailable)?),
                backoff: Backoff::Exponential {
                    initial: span(1_000_000)?,
                    cap: span(30_000_000)?,
                },
            },
            stale_while_revalidate: Some(span(2 * MAX_AGE)?),
            ..AsyncPolicy::once()
        };
        let request = Signal::request(policy, move |r| r.get(due).cloned());
        let request = request.at(due, |slot| match slot {
            Slot::Due(at) => *at,
            Slot::Fetched(_) => Tick::ZERO,
        });
        let request = graph.add(request).map_err(unavailable)?;
        // A reader keeps the request demanded.
        graph
            .add(Signal::derive(move |r| r.get(request).cloned()))
            .map_err(unavailable)?;
        Ok(Self {
            graph,
            due,
            request,
            seq: 0,
            clock: Tick::ZERO,
            attempted_at: None,
            leading: false,
        })
    }

    fn commit(&mut self, batch: Batch<u64, Slot>) -> Result<Option<CompletionToken>, Error> {
        self.seq += 1;
        let stamp = Stamp::new(RecoveryEpoch::FIRST, CommitSeq::new(self.seq));
        self.graph.commit(stamp, batch).map_err(unavailable)?;
        let report = self.graph.settle_eager(&work()).map_err(unavailable)?;
        Ok(report.commands().iter().find_map(|command| match command {
            Command::Start { token, .. } => Some(token.clone()),
            Command::Cancel { .. } => None,
        }))
    }

    /// Moves the clock to `now`, never back; the attempt it starts, if any.
    fn advance(&mut self, now: i64) -> Result<Option<CompletionToken>, Error> {
        self.clock = self.clock.max(tick(now));
        let mut batch = Batch::new();
        batch.advance_clock(self.clock);
        self.commit(batch)
    }

    /// Asks for a fetch now; the attempt it starts, if any.
    fn refetch(&mut self) -> Result<Option<CompletionToken>, Error> {
        let mut batch = Batch::new();
        batch.set(self.due, Slot::Due(self.clock));
        self.commit(batch)
    }

    /// What the request serves, and whether its fetches failed.
    fn serving(&self) -> (Option<Arc<Published>>, bool) {
        match self.graph.serving(self.request) {
            Ok(
                Serving::Ready(Slot::Fetched(p))
                | Serving::StaleWhileRevalidating(Slot::Fetched(p)),
            ) => (Some(Arc::clone(p)), false),
            Ok(Serving::Failed) => (None, true),
            _ => (None, false),
        }
    }
}

impl ProviderKeys {
    pub(crate) fn new(transport: Transport) -> Self {
        Self {
            transport,
            flights: Mutex::default(),
            landed: Condvar::new(),
        }
    }

    /// What the provider answers at `url`: a `GET`, or the `POST` of `form`.
    pub(crate) fn call(
        &self,
        url: &str,
        form: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, Error> {
        if cancel.is_cancelled() {
            return Err(Error::ProviderUnavailable);
        }
        (self.transport)(ProviderRequest { url, form, cancel })
    }

    fn lock(&self) -> Result<MutexGuard<'_, BTreeMap<Box<str>, Flight>>, Error> {
        self.flights.lock().map_err(unavailable)
    }

    /// What `issuer` publishes, holding key `kid` when one is named. It is
    /// fetched when nothing is, when what is has aged out, and when it
    /// lacks `kid` and the last fetch is a cooldown old.
    pub(crate) fn published(
        &self,
        issuer: &str,
        now: Timestamp,
        kid: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<Arc<Published>, Error> {
        let now = now.unix_micros();
        let mut flights = self.lock()?;
        for _ in 0..LOOKS {
            if cancel.is_cancelled() {
                return Err(Error::ProviderUnavailable);
            }
            if !flights.contains_key(issuer) {
                flights.insert(issuer.into(), Flight::new(tick(now))?);
            }
            let flight = flights.get_mut(issuer).ok_or(Error::ProviderUnavailable)?;
            let mut started = flight.advance(now)?;
            let (held, failed) = flight.serving();
            let lacks = |p: &Published| kid.is_some_and(|kid| !p.keys.contains_key(kid));
            let cooled = flight
                .attempted_at
                .is_none_or(|at| now >= at.saturating_add(COOLDOWN));
            let stuck = failed || held.as_deref().is_some_and(lacks);
            if started.is_none() && !flight.leading && cooled && stuck {
                started = flight.refetch()?;
            }
            if let Some(token) = started {
                flight.leading = true;
                flight.attempted_at = Some(now);
                drop(flights);
                let leading = Leading {
                    keys: self,
                    issuer,
                    token: Some(token),
                    now,
                };
                let fetched = self.fetch(issuer, cancel);
                flights = leading.land(fetched)?;
                continue;
            }
            match held {
                Some(p) if !lacks(&p) => return Ok(p),
                Some(_) | None if flight.leading => {
                    flights = self
                        .landed
                        .wait_timeout(flights, LOOK)
                        .map_err(unavailable)?
                        .0;
                }
                Some(_) => return Err(Error::FederationRefused),
                None => return Err(Error::ProviderUnavailable),
            }
        }
        Err(Error::ProviderUnavailable)
    }

    /// Ends the attempt `token` leads with what it fetched and wakes
    /// every caller waiting on it.
    fn land(
        &self,
        issuer: &str,
        token: CompletionToken,
        fetched: Result<Published, Error>,
        now: i64,
    ) -> Result<MutexGuard<'_, BTreeMap<Box<str>, Flight>>, Error> {
        let mut flights = self.lock()?;
        let flight = flights.get_mut(issuer).ok_or(Error::ProviderUnavailable)?;
        land(flight, token, fetched, now);
        self.landed.notify_all();
        Ok(flights)
    }

    fn fetch(&self, issuer: &str, cancel: &CancellationToken) -> Result<Published, Error> {
        let config = format!(
            "{}/.well-known/openid-configuration",
            issuer.trim_end_matches('/')
        );
        let meta = Json::parse(&self.call(&config, None, cancel)?);
        let meta = meta.ok_or(Error::ProviderUnavailable)?;
        let url = |name: &str| {
            let url = meta.get(name).and_then(Json::as_str);
            url.filter(|u| u.starts_with("https://"))
                .ok_or(Error::FederationRefused)
        };
        if meta.get("issuer").and_then(Json::as_str) != Some(issuer) {
            return Err(Error::FederationRefused);
        }
        let jwks = Json::parse(&self.call(url("jwks_uri")?, None, cancel)?);
        Ok(Published {
            authorize: url("authorization_endpoint")?.into(),
            token: url("token_endpoint")?.into(),
            keys: keys(&jwks.ok_or(Error::ProviderUnavailable)?),
        })
    }
}

/// The attempt a caller leads while it fetches. Dropped before it lands,
/// as when the transport panics, it lands as failed, so no caller waits
/// on a leader that is gone and the next one may fetch.
struct Leading<'a> {
    keys: &'a ProviderKeys,
    issuer: &'a str,
    token: Option<CompletionToken>,
    now: i64,
}

impl<'a> Leading<'a> {
    fn land(
        mut self,
        fetched: Result<Published, Error>,
    ) -> Result<MutexGuard<'a, BTreeMap<Box<str>, Flight>>, Error> {
        let token = self.token.take().ok_or(Error::ProviderUnavailable)?;
        self.keys.land(self.issuer, token, fetched, self.now)
    }
}

impl Drop for Leading<'_> {
    fn drop(&mut self) {
        if let Some(token) = self.token.take() {
            let failed = Err(Error::ProviderUnavailable);
            drop(self.keys.land(self.issuer, token, failed, self.now));
        }
    }
}

/// Ends the attempt `token` with what it fetched and, after a success,
/// defers the next fetch until the keys age out.
fn land(flight: &mut Flight, token: CompletionToken, fetched: Result<Published, Error>, now: i64) {
    flight.leading = false;
    let ok = fetched.is_ok();
    let completion = fetched.map_or(Completion::Failed, |p| {
        Completion::Succeeded(Slot::Fetched(Arc::new(p)))
    });
    let mut batch = Batch::new();
    batch.complete(flight.request, token, completion);
    if flight.commit(batch).is_ok() && ok {
        let next = tick(now).max(flight.clock).get().saturating_add(MAX_AGE);
        let mut batch = Batch::new();
        batch.set(flight.due, Slot::Due(Tick::new(next)));
        // A refused deferral leaves the keys due now: the next caller
        // refreshes them.
        flight.commit(batch).ok();
    }
}

/// The signing keys of a JWK set, by key id. A key of another type or
/// curve, or one whose `use`, `alg` or `key_ops` (RFC 7517 §4) names
/// anything but verifying its own algorithm's signatures, is skipped, and
/// a key id named twice keeps neither key.
fn keys(set: &Json) -> BTreeMap<String, Jwk> {
    let mut keys = BTreeMap::new();
    let mut twice = Vec::new();
    let Some(Json::Array(listed)) = set.get("keys") else {
        return keys;
    };
    for jwk in listed {
        let text = |name: &str| jwk.get(name).and_then(Json::as_str);
        let bytes = |name: &str| text(name).and_then(|t| URL_SAFE_NO_PAD.decode(t).ok());
        let (key, alg) = match (text("kty"), text("crv"), bytes("x"), jwk.get("y")) {
            (Some("EC"), Some("P-256"), Some(x), Some(_)) => match bytes("y") {
                Some(y) if x.len() == 32 && y.len() == 32 => {
                    (Jwk::Es256([&[4][..], &x, &y].concat()), "ES256")
                }
                Some(_) | None => continue,
            },
            (Some("OKP"), Some("Ed25519"), Some(x), None) if x.len() == 32 => {
                (Jwk::Ed25519(x), "EdDSA")
            }
            _ => continue,
        };
        let absent_or = |name: &str, fits: &dyn Fn(&Json) -> bool| jwk.get(name).is_none_or(fits);
        let verifies = |ops: &Json| {
            let Json::Array(ops) = ops else { return false };
            ops.iter().any(|op| op.as_str() == Some("verify"))
        };
        let fits = absent_or("use", &|u| u.as_str() == Some("sig"))
            && absent_or("alg", &|a| a.as_str() == Some(alg))
            && absent_or("key_ops", &verifies);
        let (Some(kid), true) = (text("kid"), fits) else {
            continue;
        };
        if keys.insert(kid.to_owned(), key).is_some() {
            twice.push(kid.to_owned());
        }
    }
    for kid in twice {
        keys.remove(&kid);
    }
    keys
}
