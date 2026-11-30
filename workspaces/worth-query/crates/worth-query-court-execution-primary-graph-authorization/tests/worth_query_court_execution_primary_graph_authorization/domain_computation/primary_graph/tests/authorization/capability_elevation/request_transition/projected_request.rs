//! Project reads for the installed elevation request operation.
use super::*;
pub(in crate::domain_computation::primary_graph::tests::authorization) fn project_request(
    phase: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<'_>,
    world: &World,
    admission: worth_query_execution::facade::domain_computation::WorthQueryAdmittedApplicationOperation<
        IdentityExecutionSchema, RequestCapabilityElevationOperation, RequestElevationInput, Account,
    >,
) -> Reads {
    let (_, projection, _) = world
        .invariant
        .project_admitted_operation(
            phase,
            &admission,
            |reader, account| {
                reader
                    .require_decision_field(account, select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountLabel"))
                    .unwrap();
            },
            AllocationPolicy::SystemAllocation,
        )
        .unwrap()
        .into_parts();
    world
        .application
        .begin_projected_application_read_attempt(
            phase,
            admission,
            projection,
            AllocationPolicy::SystemAllocation,
        )
        .unwrap()
        .complete_projected_dependencies(
            phase,
            worth_execution::ExecutionAllocationPolicy::SystemAllocation,
        )
        .unwrap()
}
