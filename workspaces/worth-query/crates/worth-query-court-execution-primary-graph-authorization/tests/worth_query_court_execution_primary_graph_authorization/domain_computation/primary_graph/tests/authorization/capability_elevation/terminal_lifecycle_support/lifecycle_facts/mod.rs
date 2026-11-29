use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_declaration::facade::application_schema::fragment::select_field;
use crate::domain_computation::primary_graph::tests::authorization::capability_elevation::terminal_lifecycle_support::*;

pub fn seal_lifecycle_fields<Operation>(
    reader: &mut worth_query_execution::facade::domain_computation::WorthQueryApplicationOperationInvariantProjectionReader<
        IdentityExecutionSchema,
        Operation,
    >,
    elevation: &ElevationIdentity,
    review: &ReviewIdentity,
) {
    reader
        .require_decision_field(
            elevation,
            select_field::<_, _, _, <CapabilityElevationIdentity as RecordSelection>::Value, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ElevationRecords, CapabilityElevation, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::CapabilityElevationFacts, "CapabilityElevationIdentity"),
        )
        .unwrap();
    reader
        .require_decision_field(
            elevation,
            select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ElevationRecords, CapabilityElevation, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::CapabilityElevationFacts, "CapabilityElevationReason"),
        )
        .unwrap();
    reader
        .require_decision_field(
            elevation,
            select_field::<_, _, _, <CapabilityElevationStatusField as RecordSelection>::Value, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ElevationRecords, CapabilityElevation, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::CapabilityElevationFacts, "CapabilityElevationStatusField"),
        )
        .unwrap();
    reader
        .require_decision_field(
            elevation,
            select_field::<_, _, _, u64, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ElevationRecords, CapabilityElevation, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::CapabilityElevationFacts, "CapabilityElevationNotBefore"),
        )
        .unwrap();
    reader
        .require_decision_field(
            elevation,
            select_field::<_, _, _, u64, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ElevationRecords, CapabilityElevation, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::CapabilityElevationFacts, "CapabilityElevationNotAfter"),
        )
        .unwrap();
    reader
        .require_decision_field(
            review,
            select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, CapabilityReview, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::CapabilityReviewFacts, "CapabilityReviewIdentity"),
        )
        .unwrap();
    reader
        .require_decision_field(
            review,
            select_field::<_, _, _, <CapabilityReviewKindField as RecordSelection>::Value, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, CapabilityReview, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::CapabilityReviewFacts, "CapabilityReviewKindField"),
        )
        .unwrap();
    reader
        .require_decision_field(
            review,
            select_field::<_, _, _, <CapabilityReviewStatusField as RecordSelection>::Value, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, CapabilityReview, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::CapabilityReviewFacts, "CapabilityReviewStatusField"),
        )
        .unwrap();
}

pub fn seal_lifecycle_relations<Operation>(
    reader: &mut worth_query_execution::facade::domain_computation::WorthQueryApplicationOperationInvariantProjectionReader<
        IdentityExecutionSchema,
        Operation,
    >,
    elevation: &ElevationIdentity,
    review: &ReviewIdentity,
) where
    CapabilityElevationRequester: OperationReads<Operation>,
    CapabilityElevationApprover: OperationReads<Operation>,
    CapabilityElevationGrant: OperationReads<Operation>,
    CapabilityElevationResource: OperationReads<Operation>,
    CapabilityElevationReview: OperationReads<Operation>,
    CapabilityReviewResource: OperationReads<Operation>,
    CapabilityReviewer: OperationReads<Operation>,
{
    reader
        .decision_relations_to(CapabilityElevationRequester::reference(), elevation)
        .unwrap();
    reader
        .decision_relations_to(CapabilityElevationApprover::reference(), elevation)
        .unwrap();
    reader
        .decision_relations_from(CapabilityElevationGrant::reference(), elevation)
        .unwrap();
    reader
        .decision_relations_from(CapabilityElevationResource::reference(), elevation)
        .unwrap();
    reader
        .decision_relations_from(CapabilityElevationReview::reference(), elevation)
        .unwrap();
    reader
        .decision_relations_from(CapabilityReviewResource::reference(), review)
        .unwrap();
    reader
        .decision_relations_to(CapabilityReviewer::reference(), review)
        .unwrap();
}
