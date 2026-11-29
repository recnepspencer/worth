use crate::domain_computation::managed_run::tests::yield_cost_bound::expected_counters::expected_workflow_yield_counters;
use crate::process::domain_computation::managed_run::tests::yield_cost_bound::*;

pub fn measured_workflow_target(unrelated_width: usize) -> stats_alloc::Stats {
    let (paused, unrelated) =
        worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_contribution::request_execution::advancement::with_advancement_for_test(|execution| {
            let bootstrap = execution.bootstrap_for_test();
            prepared_workflow_target(&execution, unrelated_width, bootstrap.execution_request())
        });
    let region = stats_alloc::Region::new(&stats_alloc::INSTRUMENTED_SYSTEM);
    let yielded = match paused.yield_run() {
        worth_query_execution::facade::domain_computation::WorthQueryWorkflowYieldOutcome::Yielded(yielded) => yielded,
        _ => panic!("eligible workflow cost target did not yield"),
    };
    let stats = region.change();
    assert_eq!(
        yielded.inspection().yield_counters(),
        expected_workflow_yield_counters()
    );
    match yielded.cleanup() {
        worth_query_execution::facade::domain_computation::WorthQueryWorkflowYieldCleanupOutcome::Complete(_) => {}
        _ => panic!("artifact-free workflow cost target did not clean up"),
    }
    drop(unrelated);
    stats
}

pub fn measured_target(unrelated_width: usize) -> stats_alloc::Stats {
    let (paused, unrelated, _, _) =
        worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_contribution::request_execution::advancement::with_advancement_for_test(|execution| {
            let bootstrap = execution.bootstrap_for_test();
            prepared_target(&execution, unrelated_width, bootstrap.execution_request())
        });
    let region = stats_alloc::Region::new(&stats_alloc::INSTRUMENTED_SYSTEM);
    let yielded = yield_target(paused);
    let stats = region.change();
    let _ = yielded.cleanup();
    drop(unrelated);
    stats
}
