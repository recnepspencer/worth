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
    super::with_operational_request(|execution| {
        for (condition, first_due, second_due) in [
            (
                BridgeTemporalCondition::from_spec(Spec::throttle_leading(100)).unwrap(),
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
            row.condition = condition.resuming_at(first_due - 7);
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
                view.notify_managed_input_change(
                    execution,
                    &parts(sequence, now),
                    None,
                    |_| true,
                    |_| true,
                )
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
    });
}

#[test]
fn throttle_keeps_an_overdue_wake_until_the_bounded_clock_promotes_it() {
    super::with_operational_request(|execution| {
        let (owner, binding, _) = installed_clock(2, 1);
        owner
            .reconcile_managed_temporal_intent(active(&binding, "intent:earlier", 1, 50))
            .unwrap();
        let mut row = active(&binding, "intent:trailing", 1, 0);
        row.condition = BridgeTemporalCondition::from_spec(Spec::throttle(100))
            .unwrap()
            .resuming_at(100);
        owner.reconcile_managed_temporal_intent(row).unwrap();
        let parts = |sequence, observed_coordinate| BridgeManagedClockObservationParts {
            binding: &binding,
            source_identity: "host:clock:billing",
            timeline_identity: "timeline:billing:v1",
            sequence,
            observed_coordinate,
        };
        let view = owner.conditional_execution_view();
        view.notify_managed_input_change(execution, &parts(1, 7), None, |_| true, |_| true)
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
            .notify_managed_input_change(execution, &next, None, |_| true, |_| true)
            .unwrap();
        assert_eq!(reset.rearmed_wakes, 0);
        let BridgeManagedClockObservationOutcome::Accepted(second) =
            view.observe_managed_clock(next).unwrap()
        else {
            panic!("expected a clock advance");
        };
        assert_eq!(second.due().wakes()[0].due_coordinate(), 107);
    });
}

#[test]
fn a_separate_gate_touch_rearms_debounce_across_a_fresh_lane() {
    super::with_operational_request(|execution| {
        use crate::facade::{
            BridgeManagedClockInstallationParts, RelationalBridgeRecordIdentityParts,
        };
        use std::sync::Arc;
        use worth_relational::facade::publication::PatchStreamPosition;

        let (owner, first, lowering) = installed_clock(1, 1);
        let view = owner.conditional_execution_view();
        let second = view
            .install_managed_clock(BridgeManagedClockInstallationParts {
                lowering: &lowering,
                binding_identity: Arc::from("query:clock:billing:successor"),
                source_identity: Arc::from(first.source_identity()),
                timeline_identity: Arc::from(first.timeline_identity()),
                maximum_active_intents: 1,
                maximum_due_wakes_per_observation: 1,
            })
            .unwrap();
        let gate = lowering.fixed_input_records().next().unwrap();
        let reminder = RelationalBridgeRecordIdentityParts::entity(0, 2, 1);
        assert_ne!(gate, reminder);
        for binding in [&first, &second] {
            let mut row = active(binding, "intent:debounce", 1, 10);
            row.condition = BridgeTemporalCondition::from_spec(Spec::debounce(10))
                .unwrap()
                .resuming_at(10);
            row.source_record_identity = reminder;
            view.reconcile_managed_temporal_intent(row).unwrap();
        }
        let parts = |binding, sequence, observed_coordinate| BridgeManagedClockObservationParts {
            binding,
            source_identity: "host:clock:billing",
            timeline_identity: "timeline:billing:v1",
            sequence,
            observed_coordinate,
        };
        let change = view
            .notify_managed_input_change(
                execution,
                &parts(&first, 1, 6),
                Some(PatchStreamPosition(1)),
                |changed| changed == gate,
                |_| true,
            )
            .unwrap();
        assert_eq!(change.rearmed_wakes, 1);
        view.inherit_managed_input_changes(execution, &first, &second)
            .unwrap();
        let duplicate = view
            .notify_managed_input_change(
                execution,
                &parts(&second, 2, 10),
                Some(PatchStreamPosition(1)),
                |changed| changed == gate,
                |_| true,
            )
            .unwrap();
        assert_eq!(duplicate.rearmed_wakes, 0);
        let BridgeManagedClockObservationOutcome::Accepted(at_original_due) =
            view.observe_managed_clock(parts(&second, 2, 10)).unwrap()
        else {
            panic!("first successor observation must advance");
        };
        assert!(at_original_due.due().wakes().is_empty());
        let BridgeManagedClockObservationOutcome::Accepted(at_quiet_window) =
            view.observe_managed_clock(parts(&second, 3, 16)).unwrap()
        else {
            panic!("quiet-window observation must advance");
        };
        let wake = &at_quiet_window.due().wakes()[0];
        assert_eq!(wake.source_record_identity(), reminder);
        assert_eq!(wake.authored_due_coordinate(), 10);
        assert_eq!(wake.due_coordinate(), 16);
    });
}

#[test]
fn a_fresh_lane_inherits_leading_throttle_suppression_without_another_wake() {
    super::with_operational_request(|execution| {
        use crate::facade::{
            BridgeManagedClockInstallationParts, RelationalBridgeRecordIdentityParts,
        };
        use std::sync::Arc;

        let (owner, first, lowering) = installed_clock(1, 1);
        let view = owner.conditional_execution_view();
        let second = view
            .install_managed_clock(BridgeManagedClockInstallationParts {
                lowering: &lowering,
                binding_identity: Arc::from("query:clock:billing:successor"),
                source_identity: Arc::from(first.source_identity()),
                timeline_identity: Arc::from(first.timeline_identity()),
                maximum_active_intents: 1,
                maximum_due_wakes_per_observation: 1,
            })
            .unwrap();
        let gate = lowering.fixed_input_records().next().unwrap();
        for binding in [&first, &second] {
            let mut row = active(binding, "intent:leading", 1, 0);
            row.condition = BridgeTemporalCondition::from_spec(Spec::throttle_leading(100))
                .unwrap()
                .resuming_at(0);
            row.source_record_identity = RelationalBridgeRecordIdentityParts::entity(0, 2, 1);
            assert_ne!(row.source_record_identity, gate);
            view.reconcile_managed_temporal_intent(row).unwrap();
        }
        let parts = |binding, sequence, observed_coordinate| BridgeManagedClockObservationParts {
            binding,
            source_identity: "host:clock:billing",
            timeline_identity: "timeline:billing:v1",
            sequence,
            observed_coordinate,
        };
        let event = |binding, sequence, tick| {
            let observation = parts(binding, sequence, tick);
            let reset = view
                .notify_managed_input_change(
                    execution,
                    &observation,
                    None,
                    |record| record == gate,
                    |_| true,
                )
                .unwrap();
            let BridgeManagedClockObservationOutcome::Accepted(observed) =
                view.observe_managed_clock(observation).unwrap()
            else {
                panic!("expected an accepted clock observation");
            };
            (reset, observed.into_due())
        };

        let (_, fired) = event(&first, 1, 7);
        assert_eq!(fired.wakes()[0].due_coordinate(), 7);
        view.inherit_managed_input_changes(execution, &first, &second)
            .unwrap();
        let (reset, suppressed) = event(&second, 2, 50);
        assert_eq!(reset.suppressed_throttle_events, 1);
        assert!(suppressed.wakes().is_empty());
        let (reset, fired) = event(&second, 3, 120);
        assert_eq!(reset.rearmed_wakes, 1);
        assert_eq!(fired.wakes().len(), 1);
        assert_eq!(fired.wakes()[0].due_coordinate(), 120);
    });
}

#[test]
fn interval_regeneration_replaces_the_exact_managed_due_wake() {
    use crate::facade::BridgeTemporalCondition;
    use worth_signal::facade::{
        ClockTick, IntervalAnchor, IntervalCondition, MissedTickPolicy, TemporalCondition,
    };

    let (owner, binding, _) = installed_clock(1, 1);
    let condition = TemporalCondition::interval(
        IntervalCondition::try_new(4)
            .unwrap()
            .with_anchor(IntervalAnchor::ExplicitTick(ClockTick::new(3)))
            .with_missed_tick_policy(MissedTickPolicy::SkipToLatest),
    );
    let mut intent = active(&binding, "intent:interval", 1, 0);
    intent.condition = BridgeTemporalCondition::new(condition.clone());
    owner.reconcile_managed_temporal_intent(intent).unwrap();
    let observe = |sequence, observed_coordinate| {
        let outcome = owner
            .observe_managed_clock(BridgeManagedClockObservationParts {
                binding: &binding,
                source_identity: "host:clock:billing",
                timeline_identity: "timeline:billing:v1",
                sequence,
                observed_coordinate,
            })
            .unwrap();
        let BridgeManagedClockObservationOutcome::Accepted(observation) = outcome else {
            panic!("fresh observation must be accepted");
        };
        observation.into_due().into_wakes().pop().unwrap()
    };
    let wake = observe(1, 12);
    assert_eq!(wake.due_coordinate(), 3);
    let report = owner
        .regenerate_managed_interval_wake(&binding, &wake)
        .unwrap();
    assert_eq!(report.scheduled().condition(), &condition);
    assert_eq!(report.suppressed_interval_count(), 1);
    assert!(owner
        .regenerate_managed_interval_wake(&binding, &wake)
        .is_err());
    let replacement = observe(2, 13);
    assert_eq!(replacement.intent_identity(), wake.intent_identity());
    assert_eq!(replacement.due_coordinate(), 11);
    assert_eq!(
        owner
            .compact_managed_retired_wakes(&binding, 0, 1)
            .unwrap()
            .retained_width(),
        0
    );
}
