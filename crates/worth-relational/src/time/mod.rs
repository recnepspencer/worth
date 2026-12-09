//! Deterministic time: schedule definitions as branch rows, durable
//! frontiers as home rows, and the six temporal combinators of worth-signal
//! deciding when each occurrence is due.

mod frontier;
mod schedule;

pub use frontier::Occurrence;
pub(crate) use frontier::{due, frontier_key, Due, Frontier};
pub use schedule::ScheduleSpec;
pub(crate) use schedule::{schedule_key, schedules_range, Definition};

use worth_signal::Tick;
use worth_value::Timestamp;

/// The schedule tick of a wall-clock instant: microseconds since the Unix
/// epoch, clamped at zero.
pub fn tick_of(instant: Timestamp) -> Tick {
    Tick::new(u64::try_from(instant.unix_micros()).unwrap_or(0))
}
