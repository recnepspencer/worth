//! Thin forwarding shims for `application_attempt` methods onto `worth-query-execution-query`.

#[allow(unused_imports, dead_code)]
mod domain_computation_primary_graph_application_attempt_idempotency_resolution {
    use worth_query_installation::facade::ApplicationSchema;
    use worth_query_execution_runtime::facade::WorthQueryApplicationIdempotencyResolutionDenial;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_attempt::WorthQueryApplicationCommitReceipt;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_attempt::WorthQueryApplicationIdempotencyBinding;
    use crate::domain_computation::application_aftermath::WorthQueryAdmittedIdempotencyRead;
    use crate::domain_computation::primary_graph::WorthQueryAdmittedApplicationOperation;
    use worth_query_execution_attempt::facade::domain_computation::primary_graph::application_attempt::idempotency_resolution_types::WorthQueryGuardedWorkflowOperationCustody;
    use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
    use crate::domain_computation::primary_graph::product_operation::context::WorthQuerySelectedProductOperation;
    impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
    where
        Schema: ApplicationSchema,
    {
        pub fn resolve_admitted_guarded_workflow_operation_custody<Operation, Input, Scope>(
            &self,
            execution: &worth_execution::ExecutionRequest<'_, '_>,
            admission: &WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
            binding: WorthQueryApplicationIdempotencyBinding,
            transition_identity: &[u8; 32],
            completed: Option<&WorthQueryApplicationCommitReceipt>,
        ) -> Result<
            WorthQueryGuardedWorkflowOperationCustody,
            WorthQueryApplicationIdempotencyResolutionDenial,
        >
        where
            Input: Clone + Send + Sync + 'static,
        {
            self.inner
                .resolve_admitted_guarded_workflow_operation_custody::<Operation, Input, Scope>(
                    execution,
                    admission,
                    binding,
                    transition_identity,
                    completed,
                )
        }
        pub fn resolve_admitted_application_idempotency<Operation, Input, Scope>(
            &self,
            phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
            admission: &WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
            binding: WorthQueryApplicationIdempotencyBinding,
        ) -> Result<
            WorthQueryAdmittedIdempotencyRead,
            WorthQueryApplicationIdempotencyResolutionDenial,
        >
        where
            Input: Clone + Send + Sync + 'static,
        {
            self.inner
                .resolve_admitted_application_idempotency::<Operation, Input, Scope>(
                    phase, admission, binding,
                )
        }
    }
}
