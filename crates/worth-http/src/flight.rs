//! One fetch per key, shared by every caller that needs it across
//! threads. The flight table decides who leads, who waits and what is
//! served; this wrapper only blocks the callers that wait, and completes
//! the attempt of a leader that is gone so none of them waits on it.
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;
use worth_query_host::{
    CancellationToken, FlightLook, FlightPolicy, FlightTable, FlightTicket, Tick, Timestamp,
};

/// How long a waiter sleeps between looks at its leader, and how many
/// such sleeps may pass without any completion before it gives up.
const LOOK: Duration = Duration::from_millis(50);
const QUIET_LOOKS: u32 = 600;

/// `at` on a tick clock counting microseconds from the Unix epoch; `None`
/// before it, where no edge clock runs.
pub(crate) fn tick_at(at: Timestamp) -> Option<Tick> {
    u64::try_from(at.unix_micros()).ok().map(Tick::new)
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
    table: Mutex<FlightTable<K, V>>,
    landed: Condvar,
}

impl<K: Ord + Clone, V: Clone + PartialEq + Send + Sync> SingleFlight<K, V> {
    pub fn new(policy: FlightPolicy) -> Self {
        Self {
            table: Mutex::new(FlightTable::new(policy)),
            landed: Condvar::new(),
        }
    }

    /// The value of `key` that `satisfies` the caller at `now`. The caller
    /// whose look starts an attempt runs `fetch` without the lock; every
    /// other caller waits for it, or is served a value already held, stale
    /// or fresh.
    ///
    /// Every key shares one condition variable, so a completion wakes the
    /// waiters of all keys; each looks again and those still waiting sleep
    /// on. Such a wake costs a waiter none of its patience: it rechecks
    /// `cancel` at least every 50 ms and gives up once 30 s pass with no
    /// completion at all, both as [`Unserved::Unavailable`].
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
        let now = tick_at(now).ok_or(Unserved::Unavailable)?;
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
        let mut quiet = 0;
        while quiet < QUIET_LOOKS {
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
                FlightLook::Wait => {
                    let waited = self.landed.wait_timeout(table, LOOK);
                    let (guard, waited) = waited.map_err(|_| Unserved::Unavailable)?;
                    table = guard;
                    quiet += u32::from(waited.timed_out());
                }
                FlightLook::Unsatisfied => return Err(Unserved::Unsatisfied),
                FlightLook::Unavailable => return Err(Unserved::Unavailable),
            }
        }
        Err(Unserved::Unavailable)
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
        self.landed.notify_all();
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
