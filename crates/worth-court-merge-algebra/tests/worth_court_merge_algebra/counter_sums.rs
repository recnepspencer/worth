//! Counters are exact, whatever their events pass through on the way.
use worth_merge_algebra::reconciler::{
    counter_delta, history_accounts_for, reconcile_counter, CounterDenial, CounterEvent,
};
use worth_merge_algebra::{Sign, SignedDelta};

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
) -> Result<SignedDelta, CounterDenial> {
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

#[test]
fn negation_is_closed_over_every_magnitude() {
    assert_eq!(SignedDelta::ZERO.negate(), SignedDelta::ZERO);
    let least = delta(i128::MIN);
    assert_eq!(
        least.negate().to_i128(),
        None,
        "beyond i128, and still exact"
    );
    assert_eq!(least.negate().negate(), least);
    let widest = SignedDelta::new(Sign::Negative, u128::MAX);
    assert_eq!(widest.negate(), SignedDelta::new(Sign::Positive, u128::MAX));
    assert_eq!(SignedDelta::new(Sign::Negative, 0), SignedDelta::ZERO);
}

/// `0 -> i128::MIN -> revert -> 0`.
#[test]
fn a_reverted_extreme_returns_to_zero() {
    let down = counter_delta(SignedDelta::ZERO, delta(i128::MIN)).unwrap();
    let events = [event(1, down), event(2, down.negate())];
    assert_eq!(merged(0, &events, &[]), Ok(SignedDelta::ZERO));
}

#[test]
fn only_the_final_sum_meets_the_column_range() {
    let huge = SignedDelta::new(Sign::Positive, u128::MAX);
    let passing = [event(1, huge), event(2, huge), event(4, huge.negate())];
    assert_eq!(
        merged(1, &passing, &[event(3, huge.negate())]),
        Ok(delta(1))
    );
    let more = SignedDelta::from_i64(i64::MAX);
    assert_eq!(
        merged(0, &[event(1, more)], &[event(2, more)]),
        Err(CounterDenial::OutOfRange)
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
        Err(CounterDenial::ForeignEvents)
    );
    assert_eq!(
        merged(1, &[shared, shared], &[]),
        Err(CounterDenial::ForeignEvents),
        "a ledger lists an event once"
    );
}

/// What retention pruned is in the base, or the merge is refused.
#[test]
fn a_history_that_lost_an_event_does_not_account_for_its_value() {
    let events = vec![event(1, delta(2)), event(2, delta(-7)), event(3, delta(4))];
    assert!(history_accounts_for(delta(10), &events, delta(9)));
    let kept = events[1..].to_vec();
    assert!(
        !history_accounts_for(delta(10), &kept, delta(9)),
        "two units lost"
    );
    assert!(
        history_accounts_for(delta(12), &kept, delta(9)),
        "folded into the base"
    );
}
