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
fn leading_throttle_releases_the_first_event_and_suppresses_the_burst() {
    let (owner, binding, _) = installed_clock(1, 1);
    let mut row = active(&binding, "intent:leading-throttle", 1, 0);
    row.condition = BridgeTemporalCondition::throttle_leading(100).unwrap();
    owner.reconcile_managed_temporal_intent(row).unwrap();
    let parts = |sequence, observed_coordinate| BridgeManagedClockObservationParts {
        binding: &binding,
        source_identity: "host:clock:billing",
        timeline_identity: "timeline:billing:v1",
        sequence,
        observed_coordinate,
    };
    let view = owner.conditional_execution_view();
    let first = parts(1, 7);
    let report = view
        .notify_managed_input_change(&first, None, |_| true)
        .unwrap();
    assert_eq!(report.rearmed_wakes, 1);
    let BridgeManagedClockObservationOutcome::Accepted(observed) =
        view.observe_managed_clock(first).unwrap()
    else {
        panic!("leading throttle clock refused");
    };
    assert_eq!(observed.due().wakes()[0].due_coordinate(), 7);
    let burst = view
        .notify_managed_input_change(&parts(2, 60), None, |_| true)
        .unwrap();
    assert_eq!(burst.suppressed_throttle_events, 1);
    assert_eq!(burst.rearmed_wakes, 0);
}
