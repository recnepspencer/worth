//! The time seam: every instant WORTH reads enters through a [`Clock`].

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::{Error, Timestamp};

/// Nanoseconds since a clock's own origin. Readings from different clocks
/// are not comparable.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct MonotonicInstant(u64);

impl MonotonicInstant {
    pub const fn from_nanos(nanos: u64) -> Self {
        Self(nanos)
    }

    pub const fn nanos(self) -> u64 {
        self.0
    }

    pub fn checked_add(self, by: Duration) -> Option<Self> {
        let by = u64::try_from(by.as_nanos()).ok()?;
        self.0.checked_add(by).map(Self)
    }

    pub fn checked_duration_since(self, earlier: Self) -> Option<Duration> {
        self.0.checked_sub(earlier.0).map(Duration::from_nanos)
    }

    /// An expired deadline (including equality) has no remaining wait.
    /// Round a positive fractional microsecond up without adding to the instant.
    pub fn remaining_micros(self, end: Self) -> Option<u64> {
        let nanos = end.0.checked_sub(self.0)?;
        (nanos != 0).then(|| nanos.div_ceil(1_000))
    }

    /// Time elapsed since `earlier`, or zero if `earlier` is later.
    pub fn saturating_duration_since(self, earlier: Self) -> Duration {
        Duration::from_nanos(self.0.saturating_sub(earlier.0))
    }
}

/// A source of monotonic and wall-clock readings.
pub trait Clock: Send + Sync {
    /// A reading that never decreases.
    fn monotonic(&self) -> MonotonicInstant;

    /// The current UTC instant.
    fn wall(&self) -> Result<Timestamp, Error>;
}

/// The operating system's clocks. The only place WORTH reads OS time.
#[derive(Clone, Copy, Debug)]
pub struct SystemClock {
    origin: Instant,
}

impl SystemClock {
    #[allow(
        clippy::disallowed_methods,
        reason = "SystemClock is the sanctioned OS time reader"
    )]
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    #[allow(
        clippy::disallowed_methods,
        reason = "SystemClock is the sanctioned OS time reader"
    )]
    fn monotonic(&self) -> MonotonicInstant {
        let elapsed = self.origin.elapsed().as_nanos();
        MonotonicInstant(u64::try_from(elapsed).unwrap_or(u64::MAX))
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "SystemClock is the sanctioned OS time reader"
    )]
    fn wall(&self) -> Result<Timestamp, Error> {
        let since_epoch =
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|_| Error::OutOfRange {
                    what: "system wall clock",
                })?;
        let micros = i64::try_from(since_epoch.as_micros()).map_err(|_| Error::OutOfRange {
            what: "system wall clock",
        })?;
        Ok(Timestamp::from_unix_micros(micros))
    }
}

/// A clock that moves only when told to: deterministic tests and replay.
#[derive(Debug)]
pub struct ManualClock {
    monotonic: AtomicU64,
    wall_micros: AtomicI64,
}

impl ManualClock {
    pub fn new(wall: Timestamp) -> Self {
        Self {
            monotonic: AtomicU64::new(0),
            wall_micros: AtomicI64::new(wall.unix_micros()),
        }
    }

    /// Advances both readings by `by`.
    pub fn advance(&self, by: Duration) -> Result<(), Error> {
        let overflow = Error::OutOfRange {
            what: "manual clock",
        };
        let nanos = u64::try_from(by.as_nanos()).map_err(|_| overflow.clone())?;
        let micros = i64::try_from(by.as_micros()).map_err(|_| overflow.clone())?;
        let current = self.monotonic.load(Ordering::SeqCst);
        let next = current.checked_add(nanos).ok_or(overflow.clone())?;
        let wall = self.wall_micros.load(Ordering::SeqCst);
        let next_wall = wall.checked_add(micros).ok_or(overflow)?;
        self.monotonic.store(next, Ordering::SeqCst);
        self.wall_micros.store(next_wall, Ordering::SeqCst);
        Ok(())
    }
}

impl Clock for ManualClock {
    fn monotonic(&self) -> MonotonicInstant {
        MonotonicInstant(self.monotonic.load(Ordering::SeqCst))
    }

    fn wall(&self) -> Result<Timestamp, Error> {
        Ok(Timestamp::from_unix_micros(
            self.wall_micros.load(Ordering::SeqCst),
        ))
    }
}
