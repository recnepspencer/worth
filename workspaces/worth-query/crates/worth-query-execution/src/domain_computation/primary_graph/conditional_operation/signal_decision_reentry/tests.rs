use super::{
    Progress, WorthQueryConditionalContinuationIdentity, WorthQueryRetainedConditionalDecision,
    WorthQueryRetainedConditionalWake, WorthQueryTemporalControlStop,
};
use crate::domain_computation::primary_graph::conditional_operation::{
    application_operation_reentry::WorthQueryTemporalTerminalFailure,
    WorthQueryConditionalReentryFailure,
};
use crate::domain_computation::primary_graph::WorthQueryApplicationCommitDenialKind;
use crate::domain_computation::WorthQueryProductStaleApplication;
use std::sync::Arc;
use worth_execution::{
    time::{ControlledTime, TimeSampler},
    CancellationToken, ExecutionRequest, SerialRequest,
};
use worth_runtime_bridge::facade::*;
use worth_runtime_world::facade::{
    CompositePublicationIntent, ProductBranchCreationIntent, RuntimeWorldBootstrapIntent,
    RuntimeWorldBootstrapOutcome, RuntimeWorldBudgets, RuntimeWorldCancellationSource,
    RuntimeWorldClock, RuntimeWorldOwner, RuntimeWorldPublicationOutcome,
};
use worth_signal::facade::{
    runtime::SignalConditionalEvaluationBudget, Aspect, AspectVersion, NodeEvaluationResult,
    SignalConditionalArtifactReuse, SignalConditionalVersionComparator,
};
use worth_testkit_relational::durable_publication::memory_runtime;

#[test]
fn awaiting_reentry_keeps_due_wake_only_for_unsettled_decisions() {
    let policy = BridgeExecutionPolicyBaseline::operational().request_policy();
    let request = SerialRequest::from_policy(&policy, CancellationToken::new(), None);
    let execution = ExecutionRequest::serial(&request);
    let relational = Arc::new(memory_runtime());
    let (mut bridge, lowering) = install_due_operation(Arc::clone(&relational));
    let mut wake = evaluated_wake(execution, &bridge, &lowering);
    let stale = stale_product(execution, &relational, &mut bridge);
    for (case, progress, unsettled) in [
        ("stale", Progress::ProductStale(stale), true),
        (
            "retryable",
            Progress::Retryable(WorthQueryConditionalReentryFailure::AbortedBeforeEffect),
            true,
        ),
        (
            "cancelled",
            Progress::ControlStopped(WorthQueryTemporalControlStop::Cancelled),
            true,
        ),
        (
            "timed out",
            Progress::ControlStopped(WorthQueryTemporalControlStop::TimedOut),
            true,
        ),
        ("committed", Progress::Committed(None), false),
        ("already committed", Progress::AlreadyCommitted(None), false),
        ("retired", Progress::RetiredNoEffect, false),
        (
            "indeterminate",
            Progress::Indeterminate(WorthQueryConditionalReentryFailure::EffectInvokerPanicked),
            false,
        ),
        (
            "terminal",
            Progress::TerminalFailure(WorthQueryTemporalTerminalFailure::ApplicationCommit(
                WorthQueryApplicationCommitDenialKind::DomainValueRejected,
            )),
            false,
        ),
    ] {
        let WorthQueryRetainedConditionalDecision::Evaluated(_, retained_progress) =
            &mut wake.decision
        else {
            panic!("fixture must evaluate the due wake");
        };
        *retained_progress = progress;
        let expected = unsettled.then_some(std::ptr::from_ref(&wake.due));
        assert_eq!(
            wake.awaiting_reentry().map(std::ptr::from_ref),
            expected,
            "{case}"
        );
    }
}

fn install_due_operation(
    relational: Arc<worth_relational::facade::runtime::RelationalRuntime>,
) -> (
    BridgeSealedRuntimeAssembly,
    Arc<BridgeInstalledConditionalLowering>,
) {
    let source = RuntimeBridgeRelationalSource::for_graph_role(relational, "primary").unwrap();
    let bridge = RuntimeBridgeBuilder::new()
        .with_relational_source(source)
        .with_native_publications()
        .without_patch_routing()
        .build()
        .unwrap();
    let mut builder = BridgeConditionalRuntimeBuilder::with_owned_signal_graph(
        bridge,
        SignalConditionalEvaluationBudget::development(),
    )
    .unwrap();
    let lowering = builder
        .install_owned_conditional(BridgeOwnedConditionalInstallationRequest {
            contract: BridgeConditionalContract::new(BridgeConditionalContractParts {
                identity: Arc::from("due-operation"),
                dependency_count: 0,
                condition_dependency_ordinals: Vec::new(),
                condition: BridgeConditionalCondition::OnDemand,
                dependency_comparator: SignalConditionalVersionComparator::Exact,
                output_comparator: SignalConditionalVersionComparator::Exact,
                artifact_reuse: SignalConditionalArtifactReuse::NotReusable,
            }),
            location: BridgeConditionalLocation::operation("due-operation"),
            dependencies: Vec::new(),
            providers: BridgeConditionalProviderSet::new()
                .trigger(DueOperation)
                .compute(DueOperation),
        })
        .unwrap();
    (builder.seal().unwrap(), lowering)
}

fn evaluated_wake(
    execution: ExecutionRequest<'_, '_>,
    bridge: &BridgeSealedRuntimeAssembly,
    lowering: &Arc<BridgeInstalledConditionalLowering>,
) -> WorthQueryRetainedConditionalWake {
    let binding = bridge
        .install_managed_clock(BridgeManagedClockInstallationParts {
            lowering,
            binding_identity: Arc::from("clock"),
            source_identity: Arc::from("source"),
            timeline_identity: Arc::from("timeline"),
            maximum_active_intents: 1,
            maximum_due_wakes_per_observation: 1,
        })
        .unwrap();
    bridge
        .reconcile_managed_temporal_intent(BridgeManagedTemporalIntentReconciliationParts {
            binding: &binding,
            identity: BridgeManagedTemporalIntentIdentity::declare("intent").unwrap(),
            revision: 1,
            condition: BridgeTemporalCondition::at_or_after(5),
            idempotency_identity: Arc::from("intent:1"),
            source_record_identity: RelationalBridgeRecordIdentityParts::entity(0, 1, 1),
            lifecycle: BridgeManagedTemporalIntentLifecycle::Active,
        })
        .unwrap();
    let BridgeManagedClockObservationOutcome::Accepted(observed) = bridge
        .observe_managed_clock(BridgeManagedClockObservationParts {
            binding: &binding,
            source_identity: "source",
            timeline_identity: "timeline",
            sequence: 1,
            observed_coordinate: 5,
        })
        .unwrap()
    else {
        panic!("clock must promote the due wake");
    };
    let due = observed.into_due().into_wakes().pop().unwrap();
    let basis = bridge
        .admit_conditional_signal_basis(lowering, bridge.admitted_signal_basis())
        .unwrap();
    let evidence = bridge
        .execute_managed_due_wake(
            execution,
            BridgeManagedConditionalExecutionRequest {
                due_wake: &due,
                lowering,
                signal_basis: &basis,
                query_binding_identity: "query",
                query_capability_identity: 1,
                snapshot_identity: "source-free",
                truth_branch_identity: None,
                bridge_snapshot_identity: None,
                triggering_correspondence: None,
                attempt: due.signal_ready_ordinal(),
            },
            &mut (),
        )
        .unwrap();
    WorthQueryRetainedConditionalWake {
        lifecycle_token: Default::default(),
        attempt: due.signal_ready_ordinal(),
        due,
        last_signal_decision: Some(super::classify_bridge_signal(&evidence)),
        decision: WorthQueryRetainedConditionalDecision::Evaluated(evidence, Progress::Eligible),
        application_attempted: true,
        continuation_identity: Some(WorthQueryConditionalContinuationIdentity {
            key: [1; 32],
            intent: [2; 32],
            product: None,
        }),
        original_retry_finish_confirmed: None,
        application_admission_canonical_work:
            worth_query_installation::facade::WorthQueryCanonicalWorkEvidence::zero(),
    }
}

fn stale_product(
    execution: ExecutionRequest<'_, '_>,
    relational: &worth_relational::facade::runtime::RelationalRuntime,
    bridge: &mut BridgeSealedRuntimeAssembly,
) -> WorthQueryProductStaleApplication {
    let world = RuntimeWorldOwner::builder()
        .with_bridge_correspondence(bridge.runtime_world_correspondence_port())
        .with_relational_services(relational.owner_component_services())
        .with_signal_services(bridge.signal_owner_services())
        .with_signal_definition_publication(
            bridge
                .take_runtime_world_signal_definition_publication()
                .unwrap(),
        )
        .with_budgets(RuntimeWorldBudgets::without_policy_limits())
        .with_clock(RuntimeWorldClock::new(Arc::new(TimeSampler::new(
            Arc::new(ControlledTime::at_unix_secs(0)),
        ))))
        .with_execution_policy(BridgeExecutionPolicyBaseline::operational().request_policy())
        .build()
        .unwrap();
    let basis = relational
        .observe_branch(&relational.main_branch_identity())
        .unwrap()
        .1;
    let RuntimeWorldBootstrapOutcome::Performed(initial) = world
        .lifecycle_port()
        .bootstrap_root(RuntimeWorldBootstrapIntent::new(
            ProductBranchCreationIntent::named("primary").unwrap(),
            basis,
            bridge.admitted_signal_basis().clone(),
            bridge.admitted_runtime_world_correspondence_basis().clone(),
        ))
        .unwrap()
    else {
        panic!("fixture must publish a World branch");
    };
    let expected = initial.product_branch().clone();
    let token = RuntimeWorldCancellationSource::new().token();
    let publication = world.publication_port();
    let prepared = publication
        .prepare_with_signal(
            expected.clone(),
            CompositePublicationIntent::with_signal(None),
            &token,
            None,
        )
        .unwrap();
    let RuntimeWorldPublicationOutcome::Performed(committed) =
        publication.execute_with_signal(execution, prepared, &mut (), &token, |_| Ok(()))
    else {
        panic!("fixture must move the World head");
    };
    drop(committed.consume());
    let stale = publication
        .prepare_with_signal(
            expected,
            CompositePublicationIntent::with_signal(None),
            &token,
            None,
        )
        .unwrap_err();
    WorthQueryProductStaleApplication::new(stale)
}

struct DueOperation;

impl BridgeConditionalProviderSemantics for DueOperation {
    type SemanticContract = &'static str;

    fn semantic_contract(&self) -> Self::SemanticContract {
        "single-due-operation"
    }

    fn retained_heap_bytes(
        &self,
        _: &Self::SemanticContract,
    ) -> Result<BridgeConditionalProviderHeapRetention, BridgeConditionalProviderRetentionOverflow>
    {
        Ok(BridgeConditionalProviderHeapRetention::none())
    }
}

impl BridgeConditionalTriggerProvider for DueOperation {
    fn requested(&self) -> bool {
        true
    }
}

impl BridgeConditionalComputeProvider for DueOperation {
    fn compute(&self, _: &mut dyn std::any::Any) -> Result<NodeEvaluationResult, String> {
        Ok(NodeEvaluationResult::from_version(
            AspectVersion::from_updates([(Aspect::new(0), 1)]),
        ))
    }
}
