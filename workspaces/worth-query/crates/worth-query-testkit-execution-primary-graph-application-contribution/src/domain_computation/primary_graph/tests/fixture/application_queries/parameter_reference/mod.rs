use worth_query_declaration::facade::application_query::ApplicationQueryParameterRef;
use worth_query_declaration::facade::application_schema::fragment::select_field;

use worth_query_declaration::facade::application_query::ApplicationQueryResultFieldRef;

use worth_query_declaration::facade::application_schema::StringApplicationValueBinding;

use crate::domain_computation::primary_graph::tests::fixture::application_queries::ActivitySequence;

use crate::domain_computation::primary_graph::tests::fixture::application_queries::ActivitySequenceResultSlot;

use crate::domain_computation::primary_graph::tests::fixture::application_queries::CrossRootQuery;

use crate::domain_computation::primary_graph::tests::fixture::application_queries::IdentityExecutionSchema;

use crate::domain_computation::primary_graph::tests::fixture::application_queries::StatusParameter;

pub fn status_parameter<Query>(
) -> ApplicationQueryParameterRef<Query, StatusParameter, StringApplicationValueBinding> {
    ApplicationQueryParameterRef::from_query_identifier("status")
}

pub fn activity_sequence_result_field() -> ApplicationQueryResultFieldRef<
    CrossRootQuery,
    ActivitySequenceResultSlot,
    IdentityExecutionSchema,
    ActivitySequence,
> {
    ApplicationQueryResultFieldRef::new("sequence", select_field::<_, _, _, u64, _, _>(crate::domain_computation::primary_graph::tests::fixture::schema_types::storage_model::ExecutionRecords, crate::domain_computation::primary_graph::tests::fixture::application_queries::Activity, crate::domain_computation::primary_graph::tests::fixture::ActivityFacts, "ActivitySequence"))
}
