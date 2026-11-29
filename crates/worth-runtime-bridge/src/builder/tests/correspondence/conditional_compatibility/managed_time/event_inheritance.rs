use std::sync::Arc;

use worth_foundational::time::TemporalConditionSpec as Spec;

use super::{active, installed_clock, with_operational_request};
use crate::facade::{
    BridgeConditionalExecutionView, BridgeInstalledConditionalLowering, BridgeManagedClockBinding,
    BridgeManagedClockInstallationParts, BridgeManagedClockObservationOutcome,
    BridgeManagedClockObservationParts, BridgeTemporalCondition,
    RelationalBridgeRecordIdentityParts,
};

fn install_successor(
    view: &BridgeConditionalExecutionView<'_>,
    predecessor: &BridgeManagedClockBinding,
    lowering: &Arc<BridgeInstalledConditionalLowering>,
) -> BridgeManagedClockBinding {
    view.install_managed_clock(BridgeManagedClockInstallationParts {
        lowering,
        binding_identity: Arc::from("query:clock:billing:successor"),
        source_identity: Arc::from(predecessor.source_identity()),
        timeline_identity: Arc::from(predecessor.timeline_identity()),
        maximum_active_intents: 1,
        maximum_due_wakes_per_observation: 1,
    })
    .unwrap()
}

fn observation(
    binding: &BridgeManagedClockBinding,
    sequence: u64,
    observed_coordinate: u64,
) -> BridgeManagedClockObservationParts<'_> {
    BridgeManagedClockObservationParts {
        binding,
        source_identity: binding.source_identity(),
        timeline_identity: binding.timeline_identity(),
        sequence,
        observed_coordinate,
    }
}

#[test]
fn a_fresh_lane_inherits_leading_throttle_suppression_without_another_wake() {
    super::with_operational_request(|execution| {
        let (owner, first, lowering) = installed_clock(1, 1);
        let view = owner.conditional_execution_view();
        let second = install_successor(&view, &first, &lowering);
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
        let event = |binding, sequence, tick| {
            let observation = observation(binding, sequence, tick);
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
        view.inherit_managed_input_changes(execution, &first, &second, [])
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
fn a_fresh_lane_promotes_the_unsettled_debounce_wake_at_its_inherited_deadline() {
    with_operational_request(|execution| {
        let (owner, first, lowering) = installed_clock(1, 1);
        let view = owner.conditional_execution_view();
        let second = install_successor(&view, &first, &lowering);
        for binding in [&first, &second] {
            let mut row = active(binding, "intent:debounce", 1, 10);
            row.condition = BridgeTemporalCondition::from_spec(Spec::debounce(10))
                .unwrap()
                .resuming_at(10);
            view.reconcile_managed_temporal_intent(row).unwrap();
        }
        let rearmed = view
            .notify_managed_input_change(
                execution,
                &observation(&first, 1, 6),
                None,
                |_| true,
                |_| true,
            )
            .unwrap();
        assert_eq!(rearmed.rearmed_wakes, 1);
        let observe = |binding, sequence, tick| {
            let BridgeManagedClockObservationOutcome::Accepted(observed) = view
                .observe_managed_clock(observation(binding, sequence, tick))
                .unwrap()
            else {
                panic!("expected an accepted clock observation");
            };
            observed.into_due()
        };
        let promoted = observe(&first, 2, 16);
        assert_eq!(promoted.wakes()[0].due_coordinate(), 16);

        view.inherit_managed_input_changes(execution, &first, &second, promoted.wakes())
            .unwrap();
        view.close_managed_clock(&first).unwrap();

        assert!(observe(&second, 3, 15).wakes().is_empty());
        let inherited = observe(&second, 4, 16);
        assert_eq!(inherited.wakes().len(), 1);
        assert_eq!(
            inherited.wakes()[0].intent_identity(),
            promoted.wakes()[0].intent_identity()
        );
        assert_eq!(inherited.wakes()[0].due_coordinate(), 16);
        assert!(observe(&second, 5, 17).wakes().is_empty());
    });
}
