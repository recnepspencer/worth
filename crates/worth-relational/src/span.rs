//! Spans of time as a home keeps them: whole, positive microseconds.

use std::time::Duration;

/// `span` in whole microseconds: `None` unless it is positive, carries no
/// fraction of a microsecond and fits a timestamp's range. Every TTL a
/// home turns into a deadline passes here, so none is silently truncated.
pub fn whole_micros(span: Duration) -> Option<i64> {
    let micros = i64::try_from(span.as_micros()).ok()?;
    (micros > 0 && span.subsec_nanos().is_multiple_of(1_000)).then_some(micros)
}
