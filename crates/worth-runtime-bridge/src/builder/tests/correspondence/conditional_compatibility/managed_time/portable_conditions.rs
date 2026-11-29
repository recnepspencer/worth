use worth_foundational::time::{IntervalAnchor, MissedTickPolicy, TemporalConditionSpec as Spec};

use super::{active, installed_clock};
use crate::facade::{
    BridgeManagedClockObservationOutcome, BridgeManagedClockObservationParts,
    BridgeTemporalCondition,
};

#[test]
fn portable_combinators_reach_the_signal_clock_with_their_own_due_coordinates() {
    for (spec, due) in [
        (Spec::after(4), 14),
        (Spec::at_or_after(15), 15),
        (Spec::debounce(6), 16),
        (Spec::throttle(7), 17),
        (Spec::stale_after(8), 18),
        (
            Spec::interval(
                4,
                IntervalAnchor::Registration,
                MissedTickPolicy::CatchUpAll,
            ),
            14,
        ),
        (
            Spec::interval(
                4,
                IntervalAnchor::FirstEvaluation,
                MissedTickPolicy::CatchUpAll,
            ),
            14,
        ),
        (
            Spec::interval(
                4,
                IntervalAnchor::ExplicitTick(19),
                MissedTickPolicy::SkipToLatest,
            ),
            19,
        ),
    ] {
        let (owner, binding, _) = installed_clock(1, 1);
        let observe = |sequence, now| {
            let result = owner
                .observe_managed_clock(BridgeManagedClockObservationParts {
                    binding: &binding,
                    source_identity: "host:clock:billing",
                    timeline_identity: "timeline:billing:v1",
                    sequence,
                    observed_coordinate: now,
                })
                .unwrap();
            let BridgeManagedClockObservationOutcome::Accepted(receipt) = result else {
                panic!("expected fresh clock observation");
            };
            receipt.into_due()
        };
        assert!(observe(1, 10).wakes().is_empty());
        let mut row = active(&binding, "intent:portable", 1, 0);
        row.condition = BridgeTemporalCondition::from_spec(spec).unwrap();
        owner.reconcile_managed_temporal_intent(row).unwrap();
        assert!(observe(2, due - 1).wakes().is_empty());
        let ready = observe(3, due);
        assert_eq!(ready.wakes()[0].due_coordinate(), due);
    }
}

#[test]
fn throttle_fires_on_its_configured_edge_in_two_successive_windows() {
    for (condition, first_due, second_due) in [
        (
            BridgeTemporalCondition::throttle_leading(100).unwrap(),
            7,
            120,
        ),
        (
            BridgeTemporalCondition::from_spec(Spec::throttle(100)).unwrap(),
            107,
            220,
        ),
    ] {
        let (owner, binding, _) = installed_clock(1, 1);
        let mut row = active(&binding, "intent:throttle", 1, 0);
        row.condition = condition;
        owner.reconcile_managed_temporal_intent(row).unwrap();
        let parts = |sequence, observed_coordinate| BridgeManagedClockObservationParts {
            binding: &binding,
            source_identity: "host:clock:billing",
            timeline_identity: "timeline:billing:v1",
            sequence,
            observed_coordinate,
        };
        let view = owner.conditional_execution_view();
        let notify = |sequence, now| {
            view.notify_managed_input_change(&parts(sequence, now), None, |_| true)
                .unwrap()
        };
        let observe = |sequence, now| {
            let BridgeManagedClockObservationOutcome::Accepted(observed) =
                view.observe_managed_clock(parts(sequence, now)).unwrap()
            else {
                panic!("expected fresh clock observation");
            };
            observed.into_due()
        };
        assert_eq!(notify(1, 7).rearmed_wakes, 1);
        if first_due > 7 {
            assert!(observe(1, 7).wakes().is_empty());
        }
        let first = observe(2, first_due);
        assert_eq!(first.wakes().len(), 1);
        assert_eq!(first.wakes()[0].due_coordinate(), first_due);
        if first_due < 60 {
            assert_eq!(notify(3, 60).suppressed_throttle_events, 1);
        }
        assert_eq!(notify(4, 120).rearmed_wakes, 1);
        if second_due == 120 {
            assert_eq!(observe(4, 120).wakes()[0].due_coordinate(), 120);
        } else {
            assert!(observe(4, 120).wakes().is_empty());
        }
        let burst = notify(5, 150);
        assert_eq!(burst.suppressed_throttle_events, 1);
        assert_eq!(burst.rearmed_wakes, 0);
        assert!(observe(5, 150).wakes().is_empty());
        if second_due > 150 {
            assert_eq!(
                observe(6, second_due).wakes()[0].due_coordinate(),
                second_due
            );
        }
    }
}

#[test]
fn throttle_keeps_an_overdue_wake_until_the_bounded_clock_promotes_it() {
    let (owner, binding, _) = installed_clock(2, 1);
    owner
        .reconcile_managed_temporal_intent(active(&binding, "intent:earlier", 1, 50))
        .unwrap();
    let mut row = active(&binding, "intent:trailing", 1, 0);
    row.condition = BridgeTemporalCondition::from_spec(Spec::throttle(100)).unwrap();
    owner.reconcile_managed_temporal_intent(row).unwrap();
    let parts = |sequence, observed_coordinate| BridgeManagedClockObservationParts {
        binding: &binding,
        source_identity: "host:clock:billing",
        timeline_identity: "timeline:billing:v1",
        sequence,
        observed_coordinate,
    };
    let view = owner.conditional_execution_view();
    view.notify_managed_input_change(&parts(1, 7), None, |_| true)
        .unwrap();
    let BridgeManagedClockObservationOutcome::Accepted(first) =
        view.observe_managed_clock(parts(2, 110)).unwrap()
    else {
        panic!("expected a clock advance");
    };
    assert_eq!(first.due().wakes()[0].due_coordinate(), 50);
    assert!(first.due().due_work_remaining());

    let next = parts(3, 120);
    let reset = view
        .notify_managed_input_change(&next, None, |_| true)
        .unwrap();
    assert_eq!(reset.rearmed_wakes, 0);
    let BridgeManagedClockObservationOutcome::Accepted(second) =
        view.observe_managed_clock(next).unwrap()
    else {
        panic!("expected a clock advance");
    };
    assert_eq!(second.due().wakes()[0].due_coordinate(), 107);
}
