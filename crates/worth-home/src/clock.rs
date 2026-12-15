//! The authority clock belongs to one open. Only covered samples survive a crash.
use crate::Error;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use worth_value::{Clock, Timestamp};

pub(super) struct Accepted(Timestamp);

impl Accepted {
    pub(super) fn timestamp(self) -> Timestamp {
        self.0
    }
}

pub(super) struct AuthorityClock {
    source: Arc<dyn Clock>,
    latest: AtomicI64,
}

impl AuthorityClock {
    pub(super) fn recovered(source: Arc<dyn Clock>, floor: i64) -> Self {
        Self {
            source,
            latest: AtomicI64::new(floor),
        }
    }

    pub(super) fn sample(&self) -> Result<Accepted, Error> {
        let wall = self
            .source
            .wall()
            .map_err(|_| Error::TimeUnavailable)?
            .unix_micros();
        let previous = self.latest.fetch_max(wall, Ordering::SeqCst);
        Ok(Accepted(Timestamp::from_unix_micros(wall.max(previous))))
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
