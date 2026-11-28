use std::collections::BTreeMap;
use std::sync::Arc;

use worth_query_testkit_execution_primary_graph_application_attempt_2::domain_computation::managed_run::tests::yield_fixture::YieldProvider;
use crate::process::domain_computation::managed_run::tests::*;

pub fn shared_yielded_workflow_peers(
    execution: &worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_contribution::request_execution::advancement::test_host_policy::TestHostRequest<'_>,
    resource_request: worth_execution::ExecutionRequest<'_, '_>,
) -> (
    worth_query_execution::facade::domain_computation::WorthQueryYieldedWorkflowRun,
    worth_query_execution::facade::domain_computation::WorthQueryYieldedWorkflowRun,
    RuntimeBridge,
    WorthQueryExecutionRuntime,
) {
    shared_yielded_workflow_peers_with_provider(
        execution,
        YieldProvider::installed(5),
        resource_request,
    )
}

pub fn shared_yielded_workflow_peers_with_provider(
    execution: &worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_contribution::request_execution::advancement::test_host_policy::TestHostRequest<'_>,

    provider: YieldProvider,
    resource_request: worth_execution::ExecutionRequest<'_, '_>,
) -> (
    worth_query_execution::facade::domain_computation::WorthQueryYieldedWorkflowRun,
    worth_query_execution::facade::domain_computation::WorthQueryYieldedWorkflowRun,
    RuntimeBridge,
    WorthQueryExecutionRuntime,
) {
    let installer = WorthQueryExecutionRuntimeInstaller::new();
    let provider_anchor = Arc::new(
        worth_query_execution::facade::integration::WorthQueryGraphProviderAnchor::install::<
            ManagedGraph,
            _,
        >(provider),
    );
    let provider_support = provider_anchor.resource_support().clone();
    let graph = worth_query_testkit_execution_primary_graph_application_attempt_2::domain_computation::managed_run::tests::workflow_provider_steps::installed_graph(
        &installer,
        "workflow-association-graph",
        provider_anchor,
    );
    let runtime =
        worth_query_testkit_execution_primary_graph_application_attempt_2::domain_computation::managed_run::tests::workflow_provider_steps::installed_runtime(installer, "workflow association");
    let lower = worth_query_testkit_execution_primary_graph_application_attempt::domain_computation::managed_run::tests::causal_fixture::managed_admission_context(&resource_request);
    let first = yield_peer(
        execution,
        &runtime,
        &graph,
        &lower,
        provider_support.clone(),
        "workflow-peer",
        resource_request,
    );
    let second = yield_peer(
        execution,
        &runtime,
        &graph,
        &lower,
        provider_support,
        "workflow-peer",
        resource_request,
    );
    (first, second, lower.bridge, runtime)
}

pub fn yield_peer(
    execution: &worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_contribution::request_execution::advancement::test_host_policy::TestHostRequest<'_>,

    runtime: &WorthQueryExecutionRuntime,
    graph: &WorthQueryInstalledGraphParticipationAuthority,
    lower: &worth_query_testkit_execution_primary_graph_application_attempt::domain_computation::managed_run::tests::causal_fixture::CausalManagedAdmissionContext,
    provider_support: worth_query_admission::facade::resource_admission::WorthQueryExecutionResourceSupport,
    label: &str,
    resource_request: worth_execution::ExecutionRequest<'_, '_>,
) -> worth_query_execution::facade::domain_computation::WorthQueryYieldedWorkflowRun {
    let operation_resources =
        worth_query_testkit_execution_primary_graph_application_attempt_2::domain_computation::provider_session::tests::admitted_yield_plan("workflow-association", 8);
    let stage_resources = admitted_plan_with_graph_support(
        "workflow-association:producer",
        8,
        graph.role(),
        provider_support,
    );
    let resources = WorthQueryAdmittedWorkflowResourcePlan::assemble(
        operation_resources,
        BTreeMap::from([("producer".to_owned(), stage_resources)]),
    );
    let operation = workflow_authority_with_stage_graph(
        runtime,
        &resources,
        "producer",
        graph,
        WorthQueryOperationGraphAccess::Observe,
    );
    let attempt = runtime
        .start_workflow_resource_attempt(&operation, resources)
        .expect("shared workflow peer resource attempt should start");
    let running = runtime
        .managed_run_admission(&lower.bridge, &lower.relational)
        .admit_workflow(&operation, attempt, lower.read_request(), resource_request)
        .expect("shared workflow peer should admit")
        .start()
        .expect("shared workflow peer should start");
    let active = {
        let installed_fixture_phase = running.fixture_phase_for_test(execution);
        running.begin_stage_graph_execution(
            &installed_fixture_phase,
            "producer",
            graph,
            WorthQueryManagedGraphCallRequest::new(WorthQueryGraphProviderCallKind::Observe, label),
        )
    }
    .expect("shared workflow provider should begin");
    let paused = {
        let fixture_phase_result = {
            let installed_fixture_phase = active.fixture_phase_for_test(execution);
            active.advance(&installed_fixture_phase)
        };
        match fixture_phase_result {
            WorthQueryWorkflowGraphStepOutcome::Continue(paused) => paused,
            _ => panic!("shared workflow peer provider did not pause"),
        }
    };
    match paused.yield_run() {
        worth_query_execution::facade::domain_computation::WorthQueryWorkflowYieldOutcome::Yielded(yielded) => yielded,
        _ => panic!("shared workflow peer should yield"),
    }
}

#[test]
fn interleaved_workflow_peers_keep_session_ledger_artifact_and_lower_bases_associated() {
    worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_contribution::request_execution::advancement::with_advancement_for_test(|active_phase| {
        let bootstrap = active_phase.bootstrap_for_test();
        let resource_request = bootstrap.execution_request();

        let phase = &active_phase;
        let execution = phase;

        let (first, second, bridge, runtime) =
            shared_yielded_workflow_peers(execution, resource_request);
        let first_binding = first.inspection().operation_binding_identity().to_owned();
        let second_binding = second.inspection().operation_binding_identity().to_owned();
        let first_logical = first.inspection().logical_run_identity().to_owned();
        let second_logical = second.inspection().logical_run_identity().to_owned();
        let first_generation = first
            .inspection()
            .artifact_evidence()
            .production_generation();
        let second_generation = second
            .inspection()
            .artifact_evidence()
            .production_generation();
        assert_ne!(first_logical, second_logical);

        let first = readmit(execution, first, &runtime, &bridge);
        let second = readmit(execution, second, &runtime, &bridge);
        let first_session = first.provider_session_identity().to_owned();
        let second_session = second.provider_session_identity().to_owned();
        let first_resource = first.resource_attempt_identity().to_owned();
        let second_resource = second.resource_attempt_identity().to_owned();
        let first_bridge = first.bridge_basis_identity().to_owned();
        let second_bridge = second.bridge_basis_identity().to_owned();
        let first_bridge_intent = worth_runtime_bridge::facade::BridgeManagedExecutionIntent::new(
            first_binding,
            first_resource.clone(),
        )
        .identity()
        .as_str()
        .to_owned();
        let second_bridge_intent = worth_runtime_bridge::facade::BridgeManagedExecutionIntent::new(
            second_binding,
            second_resource.clone(),
        )
        .identity()
        .as_str()
        .to_owned();
        let first_artifact = first.artifact_evidence();
        let second_artifact = second.artifact_evidence();
        assert_ne!(first_session, second_session);
        assert_ne!(first_resource, second_resource);
        assert_ne!(first_bridge, second_bridge);
        assert_ne!(first_bridge_intent, second_bridge_intent);
        assert_eq!(first.logical_run_identity(), first_logical);
        assert_eq!(second.logical_run_identity(), second_logical);
        assert_eq!(first_artifact.production_generation(), first_generation + 1);
        assert_eq!(
            second_artifact.production_generation(),
            second_generation + 1
        );

        let first = complete(execution, first);
        assert_eq!(
            first.provider_work().provider_session_identity(),
            first_session
        );
        let first = cleanup(first);
        assert_cleanup_association(&first, &first_resource, &first_session);

        assert_eq!(second.retained_capacity_reservation_count(), 3);
        let second = complete(execution, second);
        assert_eq!(
            second.provider_work().provider_session_identity(),
            second_session
        );
        let second = cleanup(second);
        assert_cleanup_association(&second, &second_resource, &second_session);
    });
}

#[test]
fn foreign_bridge_denial_preserves_both_workflow_peers_without_fresh_query_work() {
    worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_contribution::request_execution::advancement::with_advancement_for_test(|active_phase| {
        let bootstrap = active_phase.bootstrap_for_test();
        let resource_request = bootstrap.execution_request();

        let phase = &active_phase;
        let execution = phase;
        let active_request = execution;

        let (first, second, bridge, runtime) =
            shared_yielded_workflow_peers(execution, resource_request);
        let first_inspection = first.inspection().clone();
        let second_inspection = second.inspection().clone();
        assert_eq!(
            first_inspection.operation_binding_identity(),
            second_inspection.operation_binding_identity()
        );
        assert_ne!(
            first_inspection.yielded_attempt_identity(),
            second_inspection.yielded_attempt_identity()
        );
        let foreign_bridge = worth_query_testkit_execution_primary_graph_application_attempt::domain_computation::managed_run::tests::causal_fixture::managed_admission_context(&resource_request).bridge;
        let first = {
            let fixture_phase_result = {
                let installed_fixture_phase = first.fixture_phase_for_test(active_request);
                first.readmit_same_runtime(&installed_fixture_phase, &runtime, &foreign_bridge)
            };
            match fixture_phase_result {
                worth_query_execution::facade::domain_computation::WorthQueryWorkflowReadmissionOutcome::Denied(denied) => {
                    assert_eq!(
                denied.kind(),
                worth_query_execution::facade::domain_computation::WorthQueryWorkflowReadmissionDenialKind::BridgeReadmissionDenied
            );
                    let query = denied.readmission_evidence().query_counters();
                    assert_eq!(query.fresh_resource_attempt_count(), 0);
                    assert_eq!(query.provider_restore_attempt_count(), 0);
                    assert_eq!(query.artifact_generation_attempt_count(), 0);
                    denied.into_yielded()
                }
                _ => panic!("foreign Bridge must deny before workflow restamping"),
            }
        };
        assert_eq!(first.inspection(), &first_inspection);

        let first = readmit(execution, first, &runtime, &bridge);
        let first = cleanup(complete(execution, first));
        assert_ne!(
            first.inspection().provider_session_identity(),
            first_inspection.provider_session_identity()
        );
        let second = match second.cleanup() {
            worth_query_execution::facade::domain_computation::WorthQueryWorkflowYieldCleanupOutcome::Complete(receipt) => {
                receipt
            }
            _ => panic!("artifact-free workflow peer must clean up directly"),
        };
        assert_eq!(
            second.inspection().checkpoint().identity(),
            second_inspection.checkpoint().identity()
        );
        assert_eq!(
            second.inspection().yielded_attempt_identity(),
            second_inspection.yielded_attempt_identity()
        );
        assert_eq!(
            second.inspection().provider_session_identity(),
            second_inspection.provider_session_identity()
        );
        assert!(second.inspection().resources_released());
        assert_eq!(second.inspection().released_reservation_count(), 3);
    });
}

pub fn readmit(
    execution: &worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_contribution::request_execution::advancement::test_host_policy::TestHostRequest<'_>,

    yielded: worth_query_execution::facade::domain_computation::WorthQueryYieldedWorkflowRun,
    runtime: &WorthQueryExecutionRuntime,
    bridge: &RuntimeBridge,
) -> worth_query_execution::facade::domain_computation::WorthQueryActiveWorkflowGraphExecution {
    let active_request = execution;

    {
        let fixture_phase_result = {
            let installed_fixture_phase = yielded.fixture_phase_for_test(active_request);
            yielded.readmit_same_runtime(&installed_fixture_phase, runtime, bridge)
        };
        match fixture_phase_result {
            worth_query_execution::facade::domain_computation::WorthQueryWorkflowReadmissionOutcome::Readmitted(
                readmitted,
            ) => {
                let query = readmitted.readmission_evidence().query_counters();
                assert_eq!(query.fresh_resource_attempt_count(), 1);
                assert_eq!(query.provider_restore_attempt_count(), 1);
                assert_eq!(query.artifact_generation_attempt_count(), 1);
                assert_eq!(query.artifact_generation_commit_count(), 1);
                readmitted.into_active()
            }
            _ => panic!("rightful workflow peer should readmit"),
        }
    }
}

pub fn complete(
    execution: &worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_contribution::request_execution::advancement::test_host_policy::TestHostRequest<'_>,

    active: worth_query_execution::facade::domain_computation::WorthQueryActiveWorkflowGraphExecution,
) -> worth_query_execution::facade::domain_computation::WorthQueryWorkflowRunTerminal {
    {
        let fixture_phase_result = {
            let installed_fixture_phase = active.fixture_phase_for_test(execution);
            active.advance(&installed_fixture_phase)
        };
        match fixture_phase_result {
            WorthQueryWorkflowGraphStepOutcome::Completed(completion) => completion,
            _ => panic!("restored workflow peer should complete"),
        }
    }
    .into_running()
    .completed()
    .expect("completed workflow peer should terminalize")
}

pub fn cleanup(
    terminal: worth_query_execution::facade::domain_computation::WorthQueryWorkflowRunTerminal,
) -> worth_query_execution::facade::domain_computation::WorthQueryWorkflowRunCleanupReceipt {
    match terminal.cleanup() {
        WorthQueryWorkflowRunCleanupOutcome::Complete(receipt) => receipt,
        _ => panic!("artifact-free workflow peer should clean up"),
    }
}

pub fn assert_cleanup_association(
    cleanup: &worth_query_execution::facade::domain_computation::WorthQueryWorkflowRunCleanupReceipt,
    resource: &str,
    session: &str,
) {
    let inspection = cleanup.inspection();
    assert_eq!(inspection.run_identity(), resource);
    assert_eq!(inspection.provider_session_identity(), session);
    assert_eq!(
        inspection.provider_work().provider_session_identity(),
        session
    );
    assert!(inspection.resources_released());
    assert_eq!(inspection.released_reservation_count(), 3);
}
