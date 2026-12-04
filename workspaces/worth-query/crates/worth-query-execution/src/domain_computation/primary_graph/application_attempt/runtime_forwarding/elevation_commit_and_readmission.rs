//! Thin forwarding shims for `application_attempt` methods onto `worth-query-execution-query`.

#[allow(unused_imports, dead_code)]
mod domain_computation_primary_graph_application_attempt_provider_execution_elevation_lifecycle_elevation_request {
    use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
    use worth_query_installation::facade::ApplicationSchema;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_attempt::WorthQueryApplicationIdempotencyBinding;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_attempt::WorthQueryElevationRequestOutcome;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_attempt::WorthQueryElevationRequestProgram;
    use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
    use crate::domain_computation::primary_graph::product_operation::context::WorthQuerySelectedProductOperation;
    impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
    where
        Schema: ApplicationSchema,
    {
        pub fn compare_and_commit_elevation_request<Operation, Input, Scope>(
            &self,
            program: WorthQueryElevationRequestProgram<Schema, Operation, Input, Scope>,
            idempotency: WorthQueryApplicationIdempotencyBinding,
        ) -> WorthQueryElevationRequestOutcome
        where
            Operation: 'static,
            Input: Clone + Send + Sync + 'static,
        {
            self.inner
                .compare_and_commit_elevation_request::<Operation, Input, Scope>(
                    program,
                    idempotency,
                )
        }
    }
}

#[allow(unused_imports, dead_code)]
mod domain_computation_primary_graph_application_attempt_provider_execution_elevation_lifecycle_mandatory_review {
    use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
    use worth_query_installation::facade::ApplicationSchema;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_attempt::WorthQueryApplicationCommitDenial;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_attempt::WorthQueryApplicationIdempotencyBinding;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_attempt::WorthQueryMandatoryReviewOutcome;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_attempt::WorthQueryMandatoryReviewProgram;
    use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
    use crate::domain_computation::primary_graph::product_operation::context::WorthQuerySelectedProductOperation;
    impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
    where
        Schema: ApplicationSchema,
    {
        pub fn compare_and_commit_mandatory_review<Operation, Input, Scope>(
            &self,
            program: WorthQueryMandatoryReviewProgram<Schema, Operation, Input, Scope>,
            idempotency: WorthQueryApplicationIdempotencyBinding,
        ) -> WorthQueryMandatoryReviewOutcome
        where
            Operation: 'static,
            Input: Clone + Send + Sync + 'static,
        {
            self.inner
                .compare_and_commit_mandatory_review::<Operation, Input, Scope>(
                    program,
                    idempotency,
                )
        }
    }
}

#[allow(unused_imports, dead_code)]
mod domain_computation_primary_graph_application_attempt_effect_program_fragment {
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_attempt::effect_program::WorthQueryApplicationEffectProgramBuilder as Builder;
    use crate::domain_computation::primary_graph::fragment_view::FragmentDenial;
    use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
    use crate::domain_computation::primary_graph::product_operation::context::WorthQuerySelectedProductOperation;
    impl<S: worth_query_installation::facade::ApplicationSchema>
        WorthQueryPrimaryGraphApplicationRuntime<S>
    {
        pub fn fragment_candidate<
            'a,
            F: worth_query_declaration::facade::application_schema::fragment::Fragment,
            O,
            I,
            Scope,
        >(
            &'a self,
            candidate: &'a mut Builder<S, O, I, Scope>,
            marker: F,
        ) -> Result<
            crate::domain_computation::primary_graph::fragment_view::View<
                'a,
                F,
                crate::domain_computation::primary_graph::fragment_view::Writing<'a>,
            >,
            FragmentDenial,
        > {
            self.inner
                .fragment_candidate::<F, O, I, Scope>(candidate, marker)
        }
    }
}
