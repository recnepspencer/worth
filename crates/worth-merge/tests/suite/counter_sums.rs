//! Counters are exact, whatever their events pass through on the way.
use worth_merge::{reconcile_counter, CounterEvent, Error};
use worth_merge::{Sign, SignedDelta};

fn delta(value: i128) -> SignedDelta {
    SignedDelta::from_i128(value)
}

fn event(event: u64, weight: SignedDelta) -> CounterEvent {
    CounterEvent { event, weight }
}

fn merged(
    base: i64,
    target: &[CounterEvent],
    source: &[CounterEvent],
) -> Result<SignedDelta, Error> {
    let (least, greatest) = (delta(i64::MIN.into()), delta(i64::MAX.into()));
    let (target, source) = (target.to_vec(), source.to_vec());
    reconcile_counter(
        SignedDelta::from_i64(base),
        &target,
        &source,
        least,
        greatest,
    )
}

/// `0 -> i128::MIN -> revert -> 0`: the opposite weight lies beyond `i128`.
#[test]
fn a_reverted_extreme_returns_to_zero() {
    let down = delta(i128::MIN);
    let up = SignedDelta::new(Sign::Positive, i128::MIN.unsigned_abs());
    assert_eq!(up.to_i128(), None, "beyond i128, and still exact");
    assert_eq!(SignedDelta::new(Sign::Negative, 0), SignedDelta::ZERO);
    let events = [event(1, down), event(2, up)];
    assert_eq!(merged(0, &events, &[]), Ok(SignedDelta::ZERO));
}

#[test]
fn only_the_final_sum_meets_the_column_range() {
    let huge = SignedDelta::new(Sign::Positive, u128::MAX);
    let debit = SignedDelta::new(Sign::Negative, u128::MAX);
    let passing = [event(1, huge), event(2, huge), event(4, debit)];
    assert_eq!(merged(1, &passing, &[event(3, debit)]), Ok(delta(1)));
    let more = SignedDelta::from_i64(i64::MAX);
    assert_eq!(
        merged(0, &[event(1, more)], &[event(2, more)]),
        Err(Error::CounterOutOfRange)
    );
    assert_eq!(merged(i64::MAX, &[], &[]), Ok(more));
}

#[test]
fn an_event_counts_once_and_a_payload_it_never_had_is_foreign() {
    let shared = event(5, delta(3));
    assert_eq!(
        merged(1, &[shared], &[shared, event(9, delta(1))]),
        Ok(delta(5))
    );
    let forged = event(5, delta(4));
    assert_eq!(
        merged(1, &[shared], &[forged]),
        Err(Error::ForeignCounterEvents)
    );
    assert_eq!(
        merged(1, &[shared, shared], &[]),
        Err(Error::ForeignCounterEvents),
        "a ledger lists an event once"
    );
}

#[test]
fn overlap_is_signed_per_origin_and_removed_once_before_range_checks() {
    use worth_merge::{reconcile_counts, shared_weight};
    for (ours, theirs, common) in [
        (5, 3, 3),
        (-5, -3, -3),
        (3, -3, 0),
        (i128::MIN, i128::MIN, i128::MIN),
    ] {
        assert_eq!(shared_weight(ours, theirs), common);
        assert_eq!(shared_weight(theirs, ours), common);
    }
    assert_eq!(reconcile_counts(10, 15, 13, 3, 0, 15), Some(15));
    assert_eq!(reconcile_counts(10, 5, 7, -3, 5, 15), Some(5));
    assert_eq!(
        reconcile_counts(0, 0, 0, i128::MIN, i64::MIN, i64::MAX),
        None
    );
}
