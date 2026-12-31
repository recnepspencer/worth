//! A clock that refuses one chosen wall reading. Every step of a live poll
//! that decides authority samples the wall clock first, so refusing each
//! reading of a poll in turn fails the poll at each of its fallible steps.

use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::Arc;
use std::time::Duration;

use worth_query_decl::Timestamp;
use worth_query_open::{Clock, ManualClock};
use worth_value::{Error, MonotonicInstant};

/// No reading is refused.
const NEVER: u64 = 0;

pub struct RefusedReads {
    time: Arc<ManualClock>,
    /// Which reading from now on is refused, the next one being 1.
    refused: AtomicU64,
}

impl RefusedReads {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            time: super::clock(),
            refused: AtomicU64::new(NEVER),
        })
    }

    pub fn advance(&self, by: Duration) {
        self.time.advance(by).unwrap();
    }

    /// Runs `act` with its `nth` wall reading refused: what it answered,
    /// and whether it read the clock that often at all.
    pub fn refusing<T>(&self, nth: u64, act: impl FnOnce() -> T) -> (T, bool) {
        assert_ne!(nth, NEVER, "the first reading is 1");
        self.refused.store(nth, SeqCst);
        let answer = act();
        (answer, self.refused.swap(NEVER, SeqCst) == NEVER)
    }
}

impl Clock for RefusedReads {
    fn monotonic(&self) -> MonotonicInstant {
        self.time.monotonic()
    }

    fn wall(&self) -> Result<Timestamp, Error> {
        let left = self.refused.load(SeqCst);
        if left != NEVER {
            self.refused.store(left - 1, SeqCst);
            if left == 1 {
                return Err(Error::OutOfRange { what: "wall clock" });
            }
        }
        self.time.wall()
    }
}
