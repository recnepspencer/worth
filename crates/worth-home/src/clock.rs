//! The authority clock belongs to one open. Only covered samples survive a crash.
use crate::Error;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use worth_value::{Clock, Timestamp};

pub(super) struct Accepted {
    at: Timestamp,
    below_floor: bool,
}

impl Accepted {
    pub(super) fn timestamp(self) -> Timestamp {
        self.at
    }

    /// A clamped reading preserves visibility but cannot prove a live
    /// deadline if the source has fallen behind a recorded transition.
    pub(super) fn publication(
        self,
        depends_on_time: impl FnOnce(Timestamp) -> Result<bool, Error>,
    ) -> Result<Timestamp, Error> {
        if self.below_floor && depends_on_time(self.at)? {
            Err(Error::TimeUnavailable)
        } else {
            Ok(self.at)
        }
    }
}

pub(super) struct AuthorityClock {
    source: Arc<dyn Clock>,
    latest: AtomicI64,
    covered: AtomicI64,
}

impl AuthorityClock {
    pub(super) fn recovered(source: Arc<dyn Clock>, floor: i64) -> Self {
        Self {
            source,
            latest: AtomicI64::new(floor),
            covered: AtomicI64::new(floor),
        }
    }

    pub(super) fn sample(&self) -> Result<Accepted, Error> {
        let wall = self
            .source
            .wall()
            .map_err(|_| Error::TimeUnavailable)?
            .unix_micros();
        let previous = self.latest.fetch_max(wall, Ordering::SeqCst);
        Ok(Accepted {
            at: Timestamp::from_unix_micros(wall.max(previous)),
            below_floor: wall < self.covered.load(Ordering::SeqCst),
        })
    }

    pub(super) fn cover(&self, floor: i64) {
        self.covered.fetch_max(floor, Ordering::SeqCst);
    }

    /// The latest reading, without sampling.
    pub(super) fn latest(&self) -> i64 {
        self.latest.load(Ordering::SeqCst)
    }

    // A floor is evidence for recovery only. It cannot authorize an operation.
    pub(super) fn maintenance_floor(&self) -> i64 {
        self.sample().map_or_else(
            |_| self.latest.load(Ordering::SeqCst),
            |at| at.timestamp().unix_micros(),
        )
    }
}
