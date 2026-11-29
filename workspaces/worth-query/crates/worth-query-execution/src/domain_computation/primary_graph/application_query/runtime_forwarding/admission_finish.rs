//! Thin forwarding shims for `application_query` methods onto `worth-query-execution-query`.

#[allow(unused_imports, dead_code)]
mod domain_computation_primary_graph_application_query_admission_work_limit {
    use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
    use crate::domain_computation::primary_graph::product_operation::context::WorthQuerySelectedProductOperation;
    impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
        pub fn resolve_application_query_limits(
            &self,
            limits: worth_query_installation::facade::WorthQueryInstalledApplicationQueryLimits,
        ) -> worth_query_installation::facade::WorthQueryResolvedApplicationQueryLimits {
            self.inner.resolve_application_query_limits(limits)
        }
    }
}

#[allow(unused_imports, dead_code)]
mod domain_computation_primary_graph_application_query_admission_permission_read_authorization {
    use worth_query_declaration::facade::application_schema::ApplicationSchema;
    use worth_query_installation::facade::WorthQueryInstalledApplicationQuery;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_query::WorthQueryApplicationAuthorizationWorkEvidence;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_query::WorthQueryApplicationQueryAdmissionDenial;
    use crate::domain_computation::authorization::WorthQueryRetainedAuthorizationDecisionFacts;
    use crate::domain_computation::provider_session::WorthQueryPreparedProductReadSessionIdentity;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_query::admission::permission::selected_access::SelectedIssuedAccessRoot;
    use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
    use crate::domain_computation::primary_graph::product_operation::context::WorthQuerySelectedProductOperation;
    type ReadAuthorization = (
        WorthQueryRetainedAuthorizationDecisionFacts,
        WorthQueryApplicationAuthorizationWorkEvidence,
    );
}
