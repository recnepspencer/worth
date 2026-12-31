//! One fetch per key, shared by every caller that needs it across
//! threads. The flight table decides who leads, who waits and what is
//! served; this wrapper only blocks the callers that wait, and completes
//! the attempt of a leader that is gone so none of them waits on it.
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;
use worth_query_decl::Timestamp;
use worth_query_host::CancellationToken;
use worth_signal::{FlightLook, FlightPolicy, FlightTable, FlightTicket, Tick};

fn try_tick_of(instant: Timestamp) -> Option<Tick> {
    u64::try_from(instant.unix_micros()).ok().map(Tick::new)
}

/// Why a flight served no value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Unserved {
    /// A value is held, but it does not satisfy the caller, and the
    /// cooldown keeps it from fetching again yet.
    Unsatisfied,
    /// No value is held: the fetches failed, the caller was cancelled, or
    /// its leader did not complete in time.
    Unavailable,
}

/// Each key's value, fetched once for every caller that needs it.
pub struct SingleFlight<K, V: Clone + PartialEq + Send + Sync> {
    wait_limit: Duration,
    table: Mutex<FlightTable<K, V>>,
}

impl<K: Ord + Clone, V: Clone + PartialEq + Send + Sync> SingleFlight<K, V> {
    pub fn new(policy: FlightPolicy, wait_limit: Duration) -> Self {
        Self {
            wait_limit,
            table: Mutex::new(FlightTable::new(policy)),
        }
    }

    /// The value of `key` that `satisfies` the caller at `now`. The caller
    /// whose look starts an attempt runs `fetch` without the lock; every
    /// other caller waits for it, or is served a value already held, stale
    /// or fresh.
    ///
    /// Waiters wake when their attempt lands or their token stops.
    /// An attempt still outstanding after the configured wait is unavailable.
    ///
    /// The leader's `cancel` does not stop its `fetch`: `fetch` must watch
    /// the token itself. A fetch that errs, or a leader that unwinds,
    /// completes the attempt as failed, so its waiters are woken at once
    /// and see the retry policy's next step, never a leader that is gone.
    pub fn get<E>(
        &self,
        key: &K,
        now: Timestamp,
        satisfies: impl Fn(&V) -> bool,
        cancel: &CancellationToken,
        mut fetch: impl FnMut() -> Result<V, E>,
    ) -> Result<V, Unserved> {
        let now = try_tick_of(now).ok_or(Unserved::Unavailable)?;
        self.serve(key, now, &satisfies, cancel, &mut || fetch().ok())
    }

    fn serve(
        &self,
        key: &K,
        now: Tick,
        satisfies: &dyn Fn(&V) -> bool,
        cancel: &CancellationToken,
        fetch: &mut dyn FnMut() -> Option<V>,
    ) -> Result<V, Unserved> {
        let mut table = self.lock()?;
        loop {
            if cancel.is_cancelled() {
                return Err(Unserved::Unavailable);
            }
            let look = table.look(key, now, satisfies);
            match look.map_err(|_| Unserved::Unavailable)? {
                FlightLook::Ready(value) => return Ok(value),
                FlightLook::Lead(ticket) => {
                    drop(table);
                    let leading = Leading {
                        flight: self,
                        ticket: Some(ticket),
                    };
                    let fetched = fetch();
                    table = leading.complete(fetched)?;
                }
                FlightLook::Wait(landing) => {
                    drop(table);
                    if !landing.wait_unless_cancelled(cancel, self.wait_limit) {
                        return Err(Unserved::Unavailable);
                    }
                    table = self.lock()?;
                }
                FlightLook::Unsatisfied => return Err(Unserved::Unsatisfied),
                FlightLook::Unavailable => return Err(Unserved::Unavailable),
            }
        }
    }

    fn lock(&self) -> Result<MutexGuard<'_, FlightTable<K, V>>, Unserved> {
        self.table.lock().map_err(|_| Unserved::Unavailable)
    }

    /// Completes `ticket` and wakes every caller waiting on it. A refused
    /// completion still ends the lead, so the next caller may fetch.
    fn complete(
        &self,
        ticket: FlightTicket<K>,
        fetched: Option<V>,
    ) -> Result<MutexGuard<'_, FlightTable<K, V>>, Unserved> {
        let mut table = self.lock()?;
        table.complete(ticket, fetched).ok();
        Ok(table)
    }
}

/// The attempt a caller leads while it fetches. Dropped before it completes,
/// as when the fetch panics, it completes as failed.
struct Leading<'a, K: Ord + Clone, V: Clone + PartialEq + Send + Sync> {
    flight: &'a SingleFlight<K, V>,
    ticket: Option<FlightTicket<K>>,
}

impl<'a, K: Ord + Clone, V: Clone + PartialEq + Send + Sync> Leading<'a, K, V> {
    fn complete(
        mut self,
        fetched: Option<V>,
    ) -> Result<MutexGuard<'a, FlightTable<K, V>>, Unserved> {
        let ticket = self.ticket.take().ok_or(Unserved::Unavailable)?;
        self.flight.complete(ticket, fetched)
    }
}

impl<K: Ord + Clone, V: Clone + PartialEq + Send + Sync> Drop for Leading<'_, K, V> {
    fn drop(&mut self) {
        if let Some(ticket) = self.ticket.take() {
            drop(self.flight.complete(ticket, None));
        }
    }
}
