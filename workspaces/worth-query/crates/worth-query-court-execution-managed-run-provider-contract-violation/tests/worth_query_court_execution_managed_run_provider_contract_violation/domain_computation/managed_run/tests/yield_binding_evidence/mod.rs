use worth_query_testkit_execution_primary_graph_application_attempt_2::domain_computation::managed_run::tests::yield_fixture::YieldProvider;
use crate::process::domain_computation::managed_run::tests::*;

#[test]
fn direct_yield_exposes_one_cross_owner_authority_chain() {
    worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_contribution::request_execution::advancement::with_advancement_for_test(|active_phase| {
        let bootstrap = active_phase.bootstrap_for_test();
        let resource_request = bootstrap.execution_request();

        let phase = &active_phase;
        let execution = phase;

        let (running, graph) = managed_graph_run_with_provider(
            WorthQueryOperationGraphAccess::Observe,
            YieldProvider::installed(5),
            resource_request,
        );
        let installed_running_phase = execution.phase_for_direct_for_test(&running);

        let active = running
            .begin_graph_execution(
                &installed_running_phase,
                &graph,
                WorthQueryManagedGraphCallRequest::new(
                    WorthQueryGraphProviderCallKind::Observe,
                    "direct-yield-binding-evidence",
                ),
            )
            .expect("yield evidence provider should begin");
        let paused = match active.advance(&installed_running_phase) {
            WorthQueryDirectGraphStepOutcome::Continue(paused) => paused,
            _ => panic!("yield evidence provider did not pause"),
        };
        let yielded = match paused.yield_run() {
            worth_query_execution::facade::domain_computation::WorthQueryDirectYieldOutcome::Yielded(yielded) => yielded,
            _ => panic!("eligible evidence run did not yield"),
        };

        assert!(!yielded.inspection().operation_binding_identity().is_empty());
        assert!(!yielded
            .inspection()
            .installed_operation_identity()
            .is_empty());
        assert!(!yielded.inspection().semantic_basis_identity().is_empty());
        assert_eq!(
            yielded.inspection().installation_generation(),
            worth_query_installation::facade::WorthQueryInstallationGeneration::initial()
        );
        assert_eq!(
            yielded.inspection().provider_session_identity(),
            yielded
                .inspection()
                .provider_work()
                .provider_session_identity()
        );
        worth_query_testkit_execution_primary_graph_application_attempt_2::domain_computation::managed_run::tests::cost_bound::assert_exact_admission_work(yielded.inspection().run_counters());

        let cleanup = complete_direct_yield_cleanup(yielded);
        worth_query_testkit_execution_primary_graph_application_attempt_2::domain_computation::managed_run::tests::cost_bound::assert_exact_admission_work(cleanup.run_counters());
        assert_eq!(
            cleanup
                .checkpoint()
                .expect("yielded cleanup carries checkpoint release")
                .release_disposition(),
            worth_query_execution::facade::domain_computation::WorthQueryProviderCheckpointReleaseDisposition::Released
        );
    });
}
