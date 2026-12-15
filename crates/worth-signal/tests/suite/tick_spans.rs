//! Clock spans built from seconds, milliseconds and `Duration`s: exact
//! for configured spans, rounded up for timeouts, never zero and never
//! past `u64` microseconds.
use std::time::Duration;

use worth_signal::TickSpan;

#[test]
fn seconds_and_milliseconds_are_microsecond_spans() {
    assert_eq!(TickSpan::from_secs(60).map(TickSpan::get), Some(60_000_000));
    assert_eq!(TickSpan::from_millis(250).map(TickSpan::get), Some(250_000));
    assert_eq!(
        TickSpan::from_secs(0),
        None,
        "a zero span is unrepresentable"
    );
    assert_eq!(TickSpan::from_millis(0), None);
    assert_eq!(
        TickSpan::from_secs(u64::MAX / 1_000_000 + 1),
        None,
        "overflow is refused"
    );
    assert_eq!(TickSpan::from_millis(u64::MAX / 1_000 + 1), None);
    const MINUTE: Option<TickSpan> = TickSpan::from_secs(60);
    assert_eq!(MINUTE, TickSpan::new(60_000_000), "usable in const items");
}

#[test]
fn a_configured_span_is_whole_microseconds_or_nothing() {
    let exact = TickSpan::from_whole_micros(Duration::from_millis(3));
    assert_eq!(exact.map(TickSpan::get), Some(3_000));
    assert_eq!(
        TickSpan::from_whole_micros(Duration::from_nanos(1_500)),
        None
    );
    assert_eq!(TickSpan::from_whole_micros(Duration::ZERO), None);
    assert_eq!(TickSpan::from_whole_micros(Duration::MAX), None);
}

#[test]
fn a_timeout_rounds_up_and_refuses_what_no_tick_could_end() {
    let ceil = |d| TickSpan::from_duration_ceil(d).map(TickSpan::get);
    assert_eq!(ceil(Duration::ZERO), None);
    assert_eq!(
        ceil(Duration::from_nanos(1)),
        Some(1),
        "a positive fraction is one tick"
    );
    assert_eq!(ceil(Duration::from_nanos(1_001)), Some(2));
    assert_eq!(ceil(Duration::from_micros(7)), Some(7));
    assert_eq!(ceil(Duration::from_micros(u64::MAX)), Some(u64::MAX));
    assert_eq!(
        ceil(Duration::from_micros(u64::MAX) + Duration::from_nanos(1)),
        None,
        "rounding up past u64 is refused"
    );
    assert_eq!(
        ceil(Duration::MAX),
        None,
        "a saturated span would overflow every deadline"
    );
}
