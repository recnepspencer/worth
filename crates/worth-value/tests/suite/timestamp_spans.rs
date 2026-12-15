//! Spans become microseconds three ways: configured spans are whole or
//! refused, transport deadlines round up and saturate, clock readings
//! truncate. Deadlines bound a half-open span.
use std::time::Duration;

use worth_value::{Error, Timestamp};

fn at(micros: i64) -> Timestamp {
    Timestamp::from_unix_micros(micros)
}

#[test]
fn a_configured_span_is_whole_microseconds_or_refused() {
    assert_eq!(Timestamp::whole_micros(Duration::ZERO), Ok(0));
    assert_eq!(
        Timestamp::whole_micros(Duration::from_secs(60)),
        Ok(60_000_000)
    );
    assert_eq!(Timestamp::whole_micros(Duration::from_nanos(7_000)), Ok(7));
    let refused = |d| matches!(Timestamp::whole_micros(d), Err(Error::OutOfRange { .. }));
    assert!(
        refused(Duration::from_nanos(1)),
        "a sub-microsecond span is refused, not floored"
    );
    assert!(refused(Duration::from_nanos(1_500)));
    assert!(
        refused(Duration::MAX),
        "a span past u64 microseconds is refused"
    );
    let largest = Duration::from_micros(u64::MAX);
    assert_eq!(Timestamp::whole_micros(largest), Ok(u64::MAX));
}

#[test]
fn checked_arithmetic_refuses_fractions_and_overflow() {
    let start = at(-5);
    assert_eq!(
        start.checked_add_whole_micros(Duration::from_micros(10)),
        Ok(at(5))
    );
    assert_eq!(
        at(5).checked_sub_whole_micros(Duration::from_micros(10)),
        Ok(start)
    );
    assert_eq!(start.checked_add_whole_micros(Duration::ZERO), Ok(start));
    let range = |r: Result<Timestamp, Error>| matches!(r, Err(Error::OutOfRange { .. }));
    assert!(range(
        start.checked_add_whole_micros(Duration::from_nanos(1_001))
    ));
    assert!(range(
        start.checked_sub_whole_micros(Duration::from_nanos(999))
    ));
    assert!(range(
        Timestamp::MAX.checked_add_whole_micros(Duration::from_micros(1))
    ));
    assert!(range(
        Timestamp::MIN.checked_sub_whole_micros(Duration::from_micros(1))
    ));
    let past_i64 = Duration::from_micros(u64::MAX);
    assert!(range(Timestamp::MIN.checked_add_whole_micros(past_i64)));
}

#[test]
fn a_transport_deadline_rounds_up_and_saturates() {
    assert_eq!(at(10).saturating_add_duration(Duration::ZERO), at(10));
    assert_eq!(
        at(10).saturating_add_duration(Duration::from_nanos(1)),
        at(11)
    );
    assert_eq!(
        at(10).saturating_add_duration(Duration::from_nanos(2_001)),
        at(13)
    );
    assert_eq!(
        at(10).saturating_add_duration(Duration::from_micros(2)),
        at(12)
    );
    assert_eq!(
        at(-3).saturating_add_duration(Duration::MAX),
        Timestamp::MAX
    );
    assert_eq!(
        at(1).saturating_add_duration(Duration::from_micros(u64::MAX)),
        Timestamp::MAX
    );
    assert_eq!(
        at(10).saturating_sub_duration(Duration::from_nanos(1)),
        at(9)
    );
    assert_eq!(
        at(10).saturating_sub_duration(Duration::MAX),
        Timestamp::MIN
    );
}

#[test]
fn a_clock_reading_truncates_into_its_microsecond() {
    let epoch = Timestamp::UNIX_EPOCH;
    assert_eq!(
        epoch.checked_add_elapsed(Duration::from_nanos(1_999)),
        Ok(at(1))
    );
    assert_eq!(
        at(-2).checked_add_elapsed(Duration::from_nanos(999)),
        Ok(at(-2))
    );
    let refused = Timestamp::MAX.checked_add_elapsed(Duration::from_micros(1));
    assert!(matches!(refused, Err(Error::OutOfRange { .. })));
}

#[test]
fn a_deadline_has_passed_at_itself() {
    let deadline = at(100);
    assert!(!deadline.is_expired_at(at(99)));
    assert!(deadline.is_expired_at(at(100)), "the span is half-open");
    assert!(deadline.is_expired_at(at(101)));
    assert_eq!(deadline.remaining_at(at(99)), Duration::from_micros(1));
    assert_eq!(deadline.remaining_at(at(100)), Duration::ZERO);
    assert_eq!(deadline.remaining_at(at(i64::MAX)), Duration::ZERO);
    let widest = Timestamp::MAX.remaining_at(Timestamp::MIN);
    assert_eq!(widest, Duration::from_micros(u64::MAX));
    assert!(!Timestamp::MAX.is_expired_at(at(-1)));
}
