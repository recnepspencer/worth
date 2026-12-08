//! Civil dates by zone: fixed offsets, POSIX rules, TZif data and clocks.
use std::time::Duration;

use worth_value::{CivilDate, Clock, Error, ManualClock, TimeZone, Timestamp, UtcOffset};

const HOUR: i64 = 3_600_000_000;

fn at(date: (i32, u8, u8), hours: i64) -> Timestamp {
    let midnight = CivilDate::from_ymd(date.0, date.1, date.2)
        .unwrap()
        .start_of_day_utc()
        .unwrap();
    Timestamp::from_unix_micros(midnight.unix_micros() + hours * HOUR)
}

#[test]
fn a_fixed_offset_shifts_the_civil_date() {
    let new_york_winter = TimeZone::fixed(UtcOffset::from_hours_east(-5).unwrap());
    assert_eq!(
        new_york_winter
            .date_at(at((2024, 1, 1), 3))
            .unwrap()
            .to_ymd(),
        (2023, 12, 31)
    );
    assert_eq!(
        new_york_winter
            .date_at(at((2024, 1, 1), 5))
            .unwrap()
            .to_ymd(),
        (2024, 1, 1)
    );
    assert!(UtcOffset::from_hours_east(26).is_err());
}

#[test]
fn a_posix_rule_switches_offsets_at_its_transitions() {
    let zone = TimeZone::from_posix_rule("EST5EDT,M3.2.0,M11.1.0").unwrap();
    let hours = |instant| zone.offset_at(instant).seconds_east() / 3_600;
    assert_eq!(hours(at((2024, 1, 15), 12)), -5);
    assert_eq!(hours(at((2024, 7, 1), 12)), -4);
    // 02:00 EST on the second Sunday of March is 07:00 UTC.
    let spring = at((2024, 3, 10), 7);
    assert_eq!(
        hours(Timestamp::from_unix_micros(spring.unix_micros() - 1)),
        -5
    );
    assert_eq!(hours(spring), -4);
    assert!(matches!(
        TimeZone::from_posix_rule("EST5EDT,M3"),
        Err(Error::MalformedZone)
    ));
}

/// A version-1 TZif file with one transition from UTC-5 to UTC+1 at `when`.
fn tzif(when: i32) -> Vec<u8> {
    let mut bytes = b"TZif".to_vec();
    bytes.push(0);
    bytes.extend([0; 15]);
    for count in [0u32, 0, 0, 1, 2, 4] {
        bytes.extend(count.to_be_bytes());
    }
    bytes.extend(when.to_be_bytes());
    bytes.push(1);
    for (offset, index) in [(-5 * 3_600i32, 0u8), (3_600, 2)] {
        bytes.extend(offset.to_be_bytes());
        bytes.extend([0, index]);
    }
    bytes.extend(b"A\0B\0");
    bytes
}

#[test]
fn tzif_transitions_pick_the_offset_in_effect() {
    let switch = at((2020, 6, 1), 0);
    let zone = TimeZone::from_tzif(&tzif((switch.unix_micros() / 1_000_000) as i32)).unwrap();
    let before = Timestamp::from_unix_micros(switch.unix_micros() - 1_000_000);
    assert_eq!(zone.offset_at(before).seconds_east(), -5 * 3_600);
    assert_eq!(zone.offset_at(switch).seconds_east(), 3_600);
    assert_eq!(zone.date_at(before).unwrap().to_ymd(), (2020, 5, 31));
    let mut truncated = tzif(0);
    truncated.pop();
    assert!(matches!(
        TimeZone::from_tzif(&truncated),
        Err(Error::MalformedZone)
    ));
    assert!(matches!(
        TimeZone::from_tzif(b"TZjf"),
        Err(Error::MalformedZone)
    ));
}

#[test]
fn a_manual_clock_moves_only_when_advanced() {
    let clock = ManualClock::new(at((2024, 12, 31), 23));
    let zone = TimeZone::fixed(UtcOffset::from_hours_east(0).unwrap());
    let start = clock.monotonic();
    assert_eq!(zone.today(&clock).unwrap().to_ymd(), (2024, 12, 31));
    clock.advance(Duration::from_secs(3_600)).unwrap();
    assert_eq!(zone.today(&clock).unwrap().to_ymd(), (2025, 1, 1));
    assert_eq!(
        clock.monotonic().saturating_duration_since(start),
        Duration::from_secs(3_600)
    );
}
