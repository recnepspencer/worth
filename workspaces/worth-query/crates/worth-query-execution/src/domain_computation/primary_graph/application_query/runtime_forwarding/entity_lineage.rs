use worth_query_declaration::facade::{
    application_query::ApplicationHistoryQueryBinding, application_schema::ApplicationSchema,
};
use worth_query_execution_query::facade::primary_graph::application_query::history::{
    SubjectQuery, SubjectResult,
};
use {
    crate::facade::primary_graph::{
        WorthQueryAdmittedApplicationHistoryCapture, WorthQueryApplicationHistoryDenial,
        WorthQueryApplicationProjection, WorthQueryPrimaryGraphApplicationRuntime,
    },
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

pub use worth_query_execution_query::facade::primary_graph::application_query::one_shot::entity_lineage::{
    WorthQueryEntityLineage, WorthQueryEntityLineagePurpose, WorthQueryEntityLineageRead,
};

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn execute_application_entity_lineage<History>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        capture: WorthQueryAdmittedApplicationHistoryCapture<'_, Schema, History>,
        purpose: WorthQueryEntityLineagePurpose,
    ) -> Result<
        WorthQueryEntityLineageRead<SubjectResult<Schema, History>>,
        WorthQueryApplicationHistoryDenial,
    >
    where
        History: ApplicationHistoryQueryBinding<Schema>,
        SubjectResult<Schema, History>:
            WorthQueryApplicationProjection<Schema, SubjectQuery<Schema, History>>,
    {
        self.inner
            .execute_application_entity_lineage(phase, capture, purpose)
    }
}
