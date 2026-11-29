pub use crate::domain_computation::managed_run::tests::provider_memory_cleanup::call_completion::complete_call;
pub use crate::domain_computation::managed_run::tests::provider_memory_cleanup::call_completion::complete_workflow_memory_call;
pub use std::sync::Mutex;

pub use crate::domain_computation::managed_run::tests::*;

pub struct EscapingMemoryProvider {
    pub retained: Arc<Mutex<Vec<WorthQueryGraphProviderRetainedMemory>>>,
}

pub struct EscapingMemoryExecution {
    pub retained: Arc<Mutex<Vec<WorthQueryGraphProviderRetainedMemory>>>,
}

impl WorthQueryGraphProviderExecution for EscapingMemoryExecution {
    fn advance(
        &mut self,
        step: &mut WorthQueryGraphProviderStep,
    ) -> Result<WorthQueryGraphProviderStepDisposition, WorthQueryGraphProviderFailure> {
        step.perform_work_unit(|| Ok(()))?;
        self.retained
            .lock()
            .expect("retained-memory fixture lock should remain available")
            .push(step.retain_bytes(32).map_err(step_failure)?);
        WorthQueryGraphProviderStepDisposition::complete("escaping-memory")
            .map_err(WorthQueryGraphProviderFailure::new)
    }

    fn dispose(&mut self) -> Result<(), WorthQueryGraphProviderFailure> {
        Ok(())
    }
}

impl WorthQueryGraphParticipationProvider<ManagedGraph> for EscapingMemoryProvider {
    type Execution = EscapingMemoryExecution;

    fn execution_resource_support(
        &self,
    ) -> worth_query_admission::facade::resource_admission::WorthQueryExecutionResourceSupport {
        worth_query_testkit_execution_primary_graph_application_attempt_2::domain_computation::provider_session::tests::execution_resource_support(
            "escaping-provider-memory",
            8,
        )
    }

    fn begin(
        &self,
        _call: &WorthQueryGraphProviderCall,
        start: &mut WorthQueryGraphProviderExecutionStart,
    ) -> Result<
        WorthQueryCooperativeGraphProviderExecution<Self::Execution>,
        WorthQueryGraphProviderFailure,
    > {
        admit_provider_execution(
            start,
            EscapingMemoryExecution {
                retained: Arc::clone(&self.retained),
            },
        )
    }
}

pub struct EscapingStartProvider {
    pub retained: Arc<Mutex<Vec<WorthQueryGraphProviderRetainedMemory>>>,
}

pub struct NeverStartedExecution;

impl WorthQueryGraphProviderExecution for NeverStartedExecution {
    fn advance(
        &mut self,
        _step: &mut WorthQueryGraphProviderStep,
    ) -> Result<WorthQueryGraphProviderStepDisposition, WorthQueryGraphProviderFailure> {
        Err(WorthQueryGraphProviderFailure::new(
            "rejected provider must never advance",
        ))
    }

    fn dispose(&mut self) -> Result<(), WorthQueryGraphProviderFailure> {
        Ok(())
    }
}

impl WorthQueryGraphParticipationProvider<ManagedGraph> for EscapingStartProvider {
    type Execution = NeverStartedExecution;

    fn execution_resource_support(
        &self,
    ) -> worth_query_admission::facade::resource_admission::WorthQueryExecutionResourceSupport {
        worth_query_testkit_execution_primary_graph_application_attempt_2::domain_computation::provider_session::tests::execution_resource_support(
            "escaping-start-memory",
            8,
        )
    }

    fn begin(
        &self,
        _call: &WorthQueryGraphProviderCall,
        start: &mut WorthQueryGraphProviderExecutionStart,
    ) -> Result<
        WorthQueryCooperativeGraphProviderExecution<Self::Execution>,
        WorthQueryGraphProviderFailure,
    > {
        self.retained
            .lock()
            .expect("start-memory fixture lock should remain available")
            .push(start.retain_bytes(24).map_err(step_failure)?);
        Err(WorthQueryGraphProviderFailure::new(
            "provider rejected after escaping governed start memory",
        ))
    }
}

#[test]
fn multiple_provider_calls_retain_every_live_arena_until_cleanup() {
    worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_contribution::request_execution::advancement::with_advancement_for_test(|active_phase| {
        let bootstrap = active_phase.bootstrap_for_test();
        let resource_request = bootstrap.execution_request();

        let phase = &active_phase;
        let execution = phase;

        let retained = Arc::new(Mutex::new(Vec::new()));
        let (running, graph) = managed_graph_run_with_provider(
            WorthQueryOperationGraphAccess::Observe,
            EscapingMemoryProvider {
                retained: Arc::clone(&retained),
            },
            resource_request,
        );
        let running = complete_call(execution, running, &graph, "first-memory-call");
        let running = complete_call(execution, running, &graph, "second-memory-call");
        let terminal = running
            .completed()
            .expect("receipt-bound calls should complete logically");

        assert!(terminal.provider_work().provider_retained_bytes() >= 64);
        let first_pending = terminal
            .cleanup()
            .expect_err("two escaped arenas must keep cleanup pending");
        assert_eq!(
            first_pending.failure_kind(),
            WorthQueryManagedRunCleanupFailureKind::ProviderMemoryRetained
        );
        assert_eq!(
            first_pending.disposition(),
            WorthQueryManagedRunCleanupDisposition::CleanupPending
        );
        let first_bytes = first_pending.provider_retained_bytes();

        let first = retained
            .lock()
            .expect("retained-memory fixture lock should remain available")
            .remove(0);
        drop(first);
        let second_pending = first_pending
            .retry()
            .expect_err("the second escaped arena must remain pending");
        assert!(second_pending.provider_retained_bytes() < first_bytes);
        retained
            .lock()
            .expect("retained-memory fixture lock should remain available")
            .clear();

        let cleanup = second_pending
            .retry()
            .expect("released arenas should permit exact cleanup");
        assert_eq!(
            cleanup
                .inspection()
                .provider_work()
                .provider_retained_bytes(),
            0
        );
        assert!(cleanup.inspection().provider_work().peak_retained_bytes() >= first_bytes);
        assert_eq!(cleanup.inspection().released_reservation_count(), 2);
    });
}

#[test]
fn provider_start_failure_preserves_escaped_arena_recovery() {
    worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_contribution::request_execution::advancement::with_advancement_for_test(|active_phase| {
        let bootstrap = active_phase.bootstrap_for_test();
        let resource_request = bootstrap.execution_request();

        let phase = &active_phase;
        let execution = phase;

        let retained = Arc::new(Mutex::new(Vec::new()));
        let (running, graph) = managed_graph_run_with_provider(
            WorthQueryOperationGraphAccess::Observe,
            EscapingStartProvider {
                retained: Arc::clone(&retained),
            },
            resource_request,
        );
        let installed_running_phase = execution.phase_for_direct_for_test(&running);

        let failure = match running.begin_graph_execution(
            &installed_running_phase,
            &graph,
            WorthQueryManagedGraphCallRequest::new(
                WorthQueryGraphProviderCallKind::Observe,
                "escaping-start-memory",
            ),
        ) {
            Err(failure) => failure,
            Ok(_) => panic!("provider start should reject"),
        };
        assert_eq!(
        failure.kind(),
        worth_query_execution::facade::domain_computation::WorthQueryDirectGraphExecutionStartFailureKind::ProviderStartMemoryLeaked
    );
        assert!(failure.provider_retained_bytes() >= 24);
        let terminal = failure
            .into_running()
            .terminate_for_convergence_for_test(WorthQueryManagedRunTerminalKind::Failed);
        let pending = terminal
            .cleanup()
            .expect_err("escaped start memory must keep cleanup pending");
        assert_eq!(
            pending.failure_kind(),
            WorthQueryManagedRunCleanupFailureKind::ProviderMemoryRetained
        );

        retained
            .lock()
            .expect("start-memory fixture lock should remain available")
            .clear();
        let cleanup = pending
            .retry()
            .expect("released start memory should permit physical cleanup");
        assert_eq!(
            cleanup
                .inspection()
                .provider_work()
                .provider_retained_bytes(),
            0
        );
        assert_eq!(cleanup.inspection().released_reservation_count(), 2);
    });
}

#[test]
fn workflow_cleanup_retries_each_live_provider_arena_before_completion() {
    worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_contribution::request_execution::advancement::with_advancement_for_test(|active_phase| {
        let bootstrap = active_phase.bootstrap_for_test();
        let resource_request = bootstrap.execution_request();

        let phase = &active_phase;
        let execution = phase;

        let retained = Arc::new(Mutex::new(Vec::new()));
        let installer = WorthQueryExecutionRuntimeInstaller::new();
        let provider_anchor = Arc::new(
        worth_query_execution::facade::integration::WorthQueryGraphProviderAnchor::install::<ManagedGraph, _>(
            EscapingMemoryProvider {
                retained: Arc::clone(&retained),
            },
        ),
    );
        let provider_support = provider_anchor.resource_support().clone();
        let graph = worth_query_testkit_execution_primary_graph_application_attempt_2::domain_computation::managed_run::tests::workflow_provider_steps::installed_graph(
            &installer,
            "workflow-cleanup-memory-graph",
            provider_anchor,
        );
        let runtime =
            worth_query_testkit_execution_primary_graph_application_attempt_2::domain_computation::managed_run::tests::workflow_provider_steps::installed_runtime(installer, "workflow cleanup memory");
        let operation_resources = worth_query_testkit_execution_primary_graph_application_attempt_2::domain_computation::provider_session::tests::admitted_yield_plan(
            "workflow-cleanup-memory",
            8,
        );
        let stage_resources = admitted_plan_with_graph_support(
            "workflow-cleanup-memory:stage",
            8,
            graph.role(),
            provider_support,
        );
        let resources = WorthQueryAdmittedWorkflowResourcePlan::assemble(
            operation_resources,
            BTreeMap::from([("stage".to_owned(), stage_resources)]),
        );
        let operation = workflow_authority_with_stage_graph(
            &runtime,
            &resources,
            "stage",
            &graph,
            WorthQueryOperationGraphAccess::Observe,
        );
        let running = worth_query_testkit_execution_primary_graph_application_attempt_2::domain_computation::managed_run::tests::workflow_provider_steps::admitted_workflow(
            &runtime,
            &operation,
            resources,
            resource_request,
        );
        let running =
            complete_workflow_memory_call(execution, running, &graph, "first-workflow-memory");
        let running =
            complete_workflow_memory_call(execution, running, &graph, "second-workflow-memory");
        let terminal = running
            .completed()
            .expect("receipt-bound workflow should complete");
        let first_pending = match terminal.cleanup() {
            WorthQueryWorkflowRunCleanupOutcome::Pending(pending) => pending,
            _ => panic!("two escaped workflow arenas must keep cleanup pending"),
        };
        let first_bytes = first_pending.provider_retained_bytes();
        assert!(first_bytes >= 64);

        drop(
            retained
                .lock()
                .expect("workflow retained-memory lock should remain available")
                .remove(0),
        );
        let second_pending = match first_pending.retry() {
            WorthQueryWorkflowRunCleanupOutcome::Pending(pending) => pending,
            _ => panic!("second workflow arena must retain retry authority"),
        };
        assert!(second_pending.provider_retained_bytes() < first_bytes);
        retained
            .lock()
            .expect("workflow retained-memory lock should remain available")
            .clear();
        let cleanup = match second_pending.retry() {
            WorthQueryWorkflowRunCleanupOutcome::Complete(receipt) => receipt,
            _ => panic!("released workflow arenas must permit cleanup completion"),
        };
        assert_eq!(
            cleanup
                .inspection()
                .provider_work()
                .provider_retained_bytes(),
            0
        );
        assert!(cleanup.inspection().resources_released());
        assert_eq!(cleanup.inspection().released_reservation_count(), 3);
    });
}

pub fn step_failure(
    denial: worth_query_execution::facade::domain_computation::WorthQueryGraphProviderStepDenial,
) -> WorthQueryGraphProviderFailure {
    WorthQueryGraphProviderFailure::new(denial.detail())
}

#[path = "call_completion/mod.rs"]
pub mod call_completion;
