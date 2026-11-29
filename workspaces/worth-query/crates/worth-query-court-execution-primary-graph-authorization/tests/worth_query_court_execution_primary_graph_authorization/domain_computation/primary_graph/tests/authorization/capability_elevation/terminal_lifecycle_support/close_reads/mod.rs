//! close reads.
use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_declaration::facade::application_schema::fragment::select_field;
use crate::domain_computation::primary_graph::tests::authorization::capability_elevation::terminal_lifecycle_support::*;

pub fn close_reads(
    phase_custody: &worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_contribution::request_execution::advancement::test_host_policy::TestHostRequest<'_>,
    world: &World,
    request: &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
    approved: WorthQueryApprovedElevation,
) -> CloseReads {
    let closer =
        crate::domain_computation::primary_graph::tests::authorization::capability_elevation::approval_transition::authenticated(phase_custody, world, "bob", request);
    let access = close_access(phase_custody, world, &closer, request).unwrap();
    let operation = world
        .application
        .installed_schema()
        .installed_operation(RevokeCapabilityElevationOperation::reference())
        .unwrap();
    let admission = world
        .application
        .authorize_elevation_close(
            &phase_custody.phase_for_application_for_test(&world.application),
            approved,
            access,
            &operation,
            Default::default(),
        )
        .unwrap();
    let (_, projection, _) = world
        .invariant
        .project_admitted_operation(
            &phase_custody.phase_for_application_for_test(&world.application),
            &admission,
            |reader, _| {
                seal_lifecycle_facts(reader);
                let elevation = reader
                    .resolve_entity(
                        select_field::<_, _, _, <CapabilityElevationIdentity as RecordSelection>::Value, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ElevationRecords, CapabilityElevation, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::CapabilityElevationFacts, "CapabilityElevationIdentity"),
                        "elevation-2".to_owned().into(),
                    )
                    .unwrap();
                reader
                    .require_decision_field(
                        &elevation,
                        select_field::<_, _, _, u64, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ElevationRecords, CapabilityElevation, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::CapabilityElevationFacts, "CapabilityElevationClosedAt"),
                    )
                    .unwrap();
            },
            AllocationPolicy::SystemAllocation,
        )
        .unwrap()
        .into_parts();
    world
        .application
        .begin_projected_application_read_attempt(
            &phase_custody.phase_for_application_for_test(&world.application),
            admission,
            projection,
            AllocationPolicy::SystemAllocation,
        )
        .unwrap()
        .complete_projected_dependencies(
            &phase_custody.phase_for_application_for_test(&world.application),
            ExecutionAllocationPolicy::SystemAllocation,
        )
        .unwrap()
}
