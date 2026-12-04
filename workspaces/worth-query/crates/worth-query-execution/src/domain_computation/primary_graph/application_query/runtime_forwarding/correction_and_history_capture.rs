//! Thin forwarding shims for `application_query` methods onto `worth-query-execution-query`.

#[allow(unused_imports, dead_code)]
mod domain_computation_primary_graph_application_query_one_shot_batch {
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_query::WorthQueryApplicationQueryBatchAdmission;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_query::one_shot::batch::result::WorthQueryApplicationBatchResult;
    use worth_query_execution_lineage::facade::primary_graph::application_query::one_shot::WorthQueryApplicationBatchReadDenial;
    use worth_query_declaration::facade::application_schema::ApplicationSchema;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_query::WorthQueryAdmittedApplicationQueryPlan;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_query::WorthQueryApplicationProjection;
    use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
    use crate::domain_computation::primary_graph::product_operation::context::WorthQuerySelectedProductOperation;
    impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
        pub fn execute_application_query_one_shot_in_batch<
            Query,
            Parameters,
            QueryResult,
            Principal,
            PrincipalIdentity,
            Scope,
        >(
            &self,
            phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
            plan: WorthQueryAdmittedApplicationQueryPlan<
                '_,
                Schema,
                Query,
                Parameters,
                QueryResult,
                Principal,
                PrincipalIdentity,
                Scope,
            >,
            batch: &WorthQueryApplicationQueryBatchAdmission,
        ) -> Result<
            WorthQueryApplicationBatchResult<Query, QueryResult>,
            WorthQueryApplicationBatchReadDenial,
        >
        where
            QueryResult: WorthQueryApplicationProjection<Schema, Query>,
        {
            self.inner.execute_application_query_one_shot_in_batch::<Query, Parameters, QueryResult, Principal, PrincipalIdentity, Scope>(phase, plan, batch)
        }
    }
}

#[allow(unused_imports, dead_code)]
mod domain_computation_primary_graph_application_query_one_shot_history_capture {
    use worth_query_declaration::facade::application_query::ApplicationHistoryQueryBinding;
    use worth_query_declaration::facade::application_schema::ApplicationSchema;
    use crate::domain_computation::primary_graph::application_query::history::SubjectQuery;
    use crate::domain_computation::primary_graph::application_query::history::SubjectResult;
    use crate::domain_computation::primary_graph::application_query::history::WorthQueryAdmittedApplicationHistoryCapture;
    use crate::domain_computation::primary_graph::application_query::history::WorthQueryApplicationHistoryDenial as Denial;
    use crate::domain_computation::primary_graph::application_query::WorthQueryApplicationProjection;
    use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_query::one_shot::history_capture::WorthQueryApplicationHistoryCaptureResult;
    use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
    use crate::domain_computation::primary_graph::product_operation::context::WorthQuerySelectedProductOperation;
    impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
        pub fn execute_application_history_capture<History>(
            &self,
            phase: &WorthQueryAdvancementPhase<'_>,
            capture: WorthQueryAdmittedApplicationHistoryCapture<'_, Schema, History>,
        ) -> Result<WorthQueryApplicationHistoryCaptureResult<Schema, History>, Denial>
        where
            History: ApplicationHistoryQueryBinding<Schema>,
            SubjectResult<Schema, History>:
                WorthQueryApplicationProjection<Schema, SubjectQuery<Schema, History>>,
        {
            self.inner
                .execute_application_history_capture::<History>(phase, capture)
        }
    }
}
