//! Measure the Native, World, and continuation outcomes of a bounded observation.
use super::*;

pub(super) fn observe_owner_state(world: &CourtroomWorld) -> OwnerState {
    let core = &world.application;
    let product = core.product_runtime_for_test();
    let inspection = product.inspection_port_for_test();
    let native_head = product
        .source_for_test()
        .observe_branch_basis(core.relational_branch_identity_for_test())
        .unwrap()
        .0;
    OwnerState {
        native_head,
        world_installed_commits: inspection.history_snapshot().unwrap().installed_commits(),
        world_recovery_installed: inspection.recovery_snapshot().unwrap().installed(),
        provider_commits: core
            .primary_provider_for_test()
            .published_application_commit_count_for_test(),
    }
}

pub(super) fn extract_answer(
    answer: graph::WorthQueryConditionalClockObservationOutcome<
        worth_query_testkit_host::facade::host::temporal_conditional_operation::adapters::CourtroomClock,
    >,
    charged_work: u64,
    charges: Vec<(usize, u64)>,
) -> ObserveAnswer {
    let (graph::WorthQueryConditionalClockObservationOutcome::Accepted(receipt)
    | graph::WorthQueryConditionalClockObservationOutcome::Duplicate(receipt)) = answer
    else {
        panic!("clock answer")
    };
    let row = receipt.execution_provenance().first().unwrap();
    ObserveAnswer {
        terminal: row.terminal(),
        cause: row.cause(),
        committed: receipt.committed_operation_count(),
        retained_due: receipt.retained_due_wake_count(),
        charged_work,
        charges,
    }
}

pub(super) fn observe_under_ceiling(world: &CourtroomWorld, ceiling: u64) -> ObserveAnswer {
    observe_port_under_ceiling(&mut world.conditional_clock(), ceiling)
}

pub(super) fn observe_port_under_ceiling(
    port: &mut ConditionalPort<'_>,
    ceiling: u64,
) -> ObserveAnswer {
    let observer = super::super::test_read_stops::observe_consults_for_test(|_| {});
    let source = worth_execution::CancellationSource::new();
    let host = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(None),
        source.token(),
        None,
    );
    let request = worth_execution::ExecutionRequest::serial(&host);
    let (answer, report) = request
        .run(
            worth_execution::ExecutionWorkCeiling::new(Some(ceiling)),
            |_| port.observe(&request),
        )
        .unwrap();
    extract_answer(
        answer,
        report.charged_work(),
        super::super::test_read_stops::charged_prefixes_for_test(&observer),
    )
}

pub(super) fn observe_continuation_under_ceiling(
    port: &mut ConditionalPort<'_>,
    bridge_work: u64,
    ceiling: u64,
) -> ObserveAnswer {
    let observer = super::super::test_read_stops::observe_consults_for_test(|_| {});
    let source = worth_execution::CancellationSource::new();
    let host = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(None),
        source.token(),
        None,
    );
    let request = worth_execution::ExecutionRequest::serial(&host);
    let (answer, report) = request
        .run(
            worth_execution::ExecutionWorkCeiling::new(Some(ceiling)),
            |_| {
                request
                    .run_native_with_checkpoint(|ctx| ctx.checkpoint(bridge_work).unwrap())
                    .unwrap();
                port.reenter_retained_wakes_continuation_for_test(&request)
            },
        )
        .unwrap();
    extract_answer(
        answer,
        report.charged_work(),
        super::super::test_read_stops::charged_prefixes_for_test(&observer),
    )
}
