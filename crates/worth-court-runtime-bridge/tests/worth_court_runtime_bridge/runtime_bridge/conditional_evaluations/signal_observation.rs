//! A native comparator filters managed Signal delivery at the Bridge boundary.
use super::*;
use worth_signal::facade::ObservationPolicy;

#[test]
fn equivalent_conditional_output_recomputes_without_meaningful_delivery() {
    let mut builder = source_free_builder();
    let lowering = builder
        .install_owned_conditional(BridgeOwnedConditionalInstallationRequest {
            contract: BridgeConditionalContract::new(BridgeConditionalContractParts {
                identity: Arc::from("computed-output"),
                dependency_count: 0,
                condition_dependency_ordinals: Vec::new(),
                condition: BridgeConditionalCondition::OnDemand,
                dependency_comparator: SignalConditionalVersionComparator::Exact,
                output_comparator: SignalConditionalVersionComparator::RuntimeResolved,
                artifact_reuse: SignalConditionalArtifactReuse::NotReusable,
            }),
            location: BridgeConditionalLocation::operation("computed-output"),
            dependencies: Vec::new(),
            providers: BridgeConditionalProviderSet::new()
                .trigger(Requested)
                .compute(VersionCompute)
                .output_comparator(ParityComparator),
        })
        .unwrap();
    let owner = builder.seal().unwrap();
    let binding = owner
        .install_managed_clock(BridgeManagedClockInstallationParts {
            lowering: &lowering,
            binding_identity: Arc::from("query:clock:billing"),
            source_identity: Arc::from("host:clock:billing"),
            timeline_identity: Arc::from("timeline:billing:v1"),
            maximum_active_intents: 1,
            maximum_due_wakes_per_observation: 1,
        })
        .unwrap();
    let basis = owner
        .admit_conditional_signal_basis(&lowering, owner.admitted_signal_basis())
        .unwrap();
    owner
        .reconcile_managed_temporal_intent(BridgeManagedTemporalIntentReconciliationParts {
            binding: &binding,
            identity: BridgeManagedTemporalIntentIdentity::declare("intent:one").unwrap(),
            revision: 1,
            condition: BridgeTemporalCondition::at_or_after(5),
            idempotency_identity: Arc::from("intent:one:v1"),
            source_record_identity: RelationalBridgeRecordIdentityParts::entity(0, 1, 1),
            lifecycle: BridgeManagedTemporalIntentLifecycle::Active,
        })
        .unwrap();
    let request = worth_execution::SerialRequest::from_policy(
        &BridgeExecutionPolicyBaseline::operational().request_policy(),
        worth_execution::CancellationToken::new(),
        None,
    );
    let execution = worth_execution::ExecutionRequest::serial(&request);
    let subscribe = |observation| {
        binding
            .subscribe_signal(
                &execution,
                BridgeManagedSignalSubscriptionOptions {
                    observation,
                    delivery: BridgeLiveSubscriptionOptions {
                        coalescing: DeliveryCoalescing::BoundedBatch(2),
                        backpressure: BackpressurePosture::DropOldest,
                    },
                },
            )
            .unwrap()
    };
    let visited = subscribe(ObservationPolicy::visited());
    let recomputed = subscribe(ObservationPolicy::recomputed());
    let meaningful = subscribe(ObservationPolicy::meaningful_change());
    let BridgeManagedClockObservationOutcome::Accepted(accepted) = owner
        .observe_managed_clock(BridgeManagedClockObservationParts {
            binding: &binding,
            source_identity: "host:clock:billing",
            timeline_identity: "timeline:billing:v1",
            sequence: 1,
            observed_coordinate: 5,
        })
        .unwrap()
    else {
        panic!("the clock must promote the due wake");
    };
    let due = accepted.into_due().into_wakes().pop().unwrap();
    let wake_request = |attempt| BridgeManagedConditionalExecutionRequest {
        due_wake: &due,
        lowering: &lowering,
        signal_basis: &basis,
        query_binding_identity: "computed-output-query",
        query_capability_identity: 1,
        snapshot_identity: "source-free",
        truth_branch_identity: None,
        bridge_snapshot_identity: None,
        triggering_correspondence: None,
        attempt,
    };

    let initial = owner
        .execute_managed_due_wake(execution, wake_request(1), &mut 3_u64)
        .unwrap();
    assert_eq!(
        initial.signal().class(),
        SignalConditionalDecisionClass::ComputedChanged
    );
    for cursor in [&visited, &recomputed, &meaningful] {
        let delivery = cursor.read_one(&execution).unwrap().unwrap();
        assert_eq!(delivery.deliveries().len(), 1);
        cursor.acknowledge(&execution, &delivery).unwrap();
    }

    let decision = owner
        .conditional_execution_view()
        .reconsider_managed_due_wake(execution, wake_request(2), Some(&initial), &mut 5_u64)
        .unwrap();
    assert_eq!(
        decision.signal().class(),
        SignalConditionalDecisionClass::ComputedRevertedClean
    );
    assert_eq!(decision.signal().counters().compute_contacts, 1);
    assert_eq!(decision.signal().output_version(), 3);
    for cursor in [&visited, &recomputed] {
        let delivery = cursor.read_one(&execution).unwrap().unwrap();
        assert_eq!(delivery.deliveries().len(), 1);
        cursor.acknowledge(&execution, &delivery).unwrap();
        assert!(cursor.read_one(&execution).unwrap().is_none());
    }
    assert!(meaningful.read_one(&execution).unwrap().is_none());
}
