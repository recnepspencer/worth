//! A wall clock a simulator sets anywhere, backwards included, so a home
//! is judged against a clock stepped back across a crash or a reopen.

use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use worth_query_host::{Clock, Timestamp};
use worth_value::MonotonicInstant;

pub struct SetClock(AtomicI64);

impl SetClock {
    pub fn at(micros: i64) -> Self {
        Self(AtomicI64::new(micros))
    }

    pub fn now_micros(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }

    pub fn forward(&self, by: Duration) {
        self.0.fetch_add(micros(by), Ordering::SeqCst);
    }

    pub fn back(&self, by: Duration) {
        self.0.fetch_sub(micros(by), Ordering::SeqCst);
    }
}

fn micros(by: Duration) -> i64 {
    i64::try_from(by.as_micros()).expect("a step fits the clock")
}

impl Clock for SetClock {
    fn monotonic(&self) -> MonotonicInstant {
        MonotonicInstant::from_nanos(0)
    }

    fn wall(&self) -> Result<Timestamp, worth_value::Error> {
        Ok(Timestamp::from_unix_micros(self.now_micros()))
    }
}
