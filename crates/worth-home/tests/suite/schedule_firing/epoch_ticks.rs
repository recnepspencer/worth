//! Schedule ticks count microseconds from the Unix epoch. Converting back
//! saturates instead of dropping a wake, and the strict direction refuses
//! instants before the epoch instead of clamping them.
use worth_home::{tick_of, timestamp_of, try_tick_of};
use worth_signal::Tick;
use worth_value::Timestamp;

#[test]
fn an_epoch_tick_maps_to_its_instant_and_saturates_past_the_latest() {
    let at = Timestamp::from_unix_micros(1_250_000);
    assert_eq!(timestamp_of(Tick::ZERO), Timestamp::UNIX_EPOCH);
    assert_eq!(timestamp_of(tick_of(at)), at);
    assert_eq!(
        timestamp_of(Tick::new(i64::MAX.cast_unsigned())),
        Timestamp::MAX
    );
    assert_eq!(timestamp_of(Tick::new(u64::MAX)), Timestamp::MAX);
    assert_eq!(
        timestamp_of(Tick::from_nanos(1_001).unwrap()),
        Timestamp::from_unix_micros(2)
    );
}

#[test]
fn only_the_strict_tick_refuses_an_instant_before_the_epoch() {
    let before = Timestamp::from_unix_micros(-1);
    assert_eq!(try_tick_of(before), None);
    assert_eq!(tick_of(before), Tick::ZERO);
    assert_eq!(try_tick_of(Timestamp::UNIX_EPOCH), Some(Tick::ZERO));
    assert_eq!(
        try_tick_of(Timestamp::MAX),
        Some(Tick::new(i64::MAX.cast_unsigned()))
    );
}
