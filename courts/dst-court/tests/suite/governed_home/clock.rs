//! A wall clock a simulator sets anywhere, backwards included, so a home
//! is judged against a clock stepped back across a crash or a reopen.
//! Forward steps also advance elapsed time for live pacing. A wall-clock
//! rollback leaves elapsed time alone.

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::Duration;

use worth_query_decl::Timestamp;
use worth_query_host::Clock;
use worth_value::MonotonicInstant;

pub struct SetClock {
    wall_micros: AtomicI64,
    elapsed_nanos: AtomicU64,
}

impl SetClock {
    pub fn at(micros: i64) -> Self {
        Self {
            wall_micros: AtomicI64::new(micros),
            elapsed_nanos: AtomicU64::new(0),
        }
    }

    pub fn now_micros(&self) -> i64 {
        self.wall_micros.load(Ordering::SeqCst)
    }

    pub fn forward(&self, by: Duration) {
        let nanos = u64::try_from(by.as_nanos()).expect("a step fits the clock");
        self.elapsed_nanos.fetch_add(nanos, Ordering::SeqCst);
        self.wall_micros.fetch_add(micros(by), Ordering::SeqCst);
    }

    pub fn back(&self, by: Duration) {
        self.wall_micros.fetch_sub(micros(by), Ordering::SeqCst);
    }
}

fn micros(by: Duration) -> i64 {
    i64::try_from(by.as_micros()).expect("a step fits the clock")
}

impl Clock for SetClock {
    fn monotonic(&self) -> MonotonicInstant {
        MonotonicInstant::from_nanos(self.elapsed_nanos.load(Ordering::SeqCst))
    }

    fn wall(&self) -> Result<Timestamp, worth_value::Error> {
        Ok(Timestamp::from_unix_micros(self.now_micros()))
    }
}
