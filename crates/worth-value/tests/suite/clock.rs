//! The time seam: a manual clock moves only when advanced.
use std::time::Duration;

use worth_value::{CivilDate, Clock, ManualClock, Timestamp};

#[test]
fn a_manual_clock_moves_only_when_advanced() {
    let new_year_eve = CivilDate::from_ymd(2024, 12, 31)
        .unwrap()
        .start_of_day_utc()
        .unwrap();
    let start_wall = Timestamp::from_unix_micros(new_year_eve.unix_micros() + 23 * 3_600_000_000);
    let clock = ManualClock::new(start_wall);
    let start = clock.monotonic();
    assert_eq!(clock.wall().unwrap(), start_wall);
    assert_eq!(clock.wall().unwrap().utc_date().to_ymd(), (2024, 12, 31));
    assert_eq!(clock.monotonic(), start, "an unadvanced clock stands still");
    clock.advance(Duration::from_secs(3_600)).unwrap();
    assert_eq!(clock.wall().unwrap().utc_date().to_ymd(), (2025, 1, 1));
    assert_eq!(
        clock.monotonic().saturating_duration_since(start),
        Duration::from_secs(3_600)
    );
}

#[test]
fn elapsed_deadlines_are_checked_and_positive_waits_round_up() {
    let instant = worth_value::MonotonicInstant::from_nanos;
    let origin = instant(0);
    let end = instant(u64::MAX);
    assert_eq!(origin.checked_duration_since(end), None);
    assert_eq!(
        end.checked_duration_since(origin),
        Some(Duration::from_nanos(u64::MAX))
    );
    assert_eq!(origin.checked_add(Duration::MAX), None);
    assert_eq!(end.checked_add(Duration::from_nanos(1)), None);
    assert_eq!(origin.remaining_micros(end), Some(18_446_744_073_709_552));
    for (now, wait) in [
        (0, Some(2)),
        (1, Some(1)),
        (1000, Some(1)),
        (1001, None),
        (1002, None),
    ] {
        assert_eq!(instant(now).remaining_micros(instant(1001)), wait);
    }
}
