//! Thin forwarding shims for `application_attempt` methods onto `worth-query-execution-query`.

#[allow(unused_imports, dead_code)]
mod domain_computation_primary_graph_application_attempt_read_set_admission {
    use worth_query_execution_attempt::facade::domain_computation::primary_graph::application_attempt::read_set::*;
    use worth_query_declaration::facade::application_schema::ApplicationSchema;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_attempt::WorthQueryApplicationAttemptDenial;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_attempt::WorthQueryProjectedApplicationMutation;
    use crate::domain_computation::authorization::WorthQueryAdmittedApplicationOperation;
    use worth_query_execution_lineage::facade::primary_graph::invariant_projection::WorthQueryApplicationOperationInvariantProjectionSnapshot;
    use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
    use crate::domain_computation::primary_graph::product_operation::context::WorthQuerySelectedProductOperation;
    impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
    where
        Schema: ApplicationSchema,
    {
        pub fn begin_application_read_attempt<'request, 'authority, Operation, Input, Scope>(
            &self,
            execution: &worth_execution::ExecutionRequest<'request, 'authority>,
            admission: WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
        ) -> Result<
            WorthQueryApplicationReadAttempt<'request, 'authority, Schema, Operation, Input, Scope>,
            WorthQueryApplicationAttemptDenial,
        > {
            self.inner
                .begin_application_read_attempt::<Operation, Input, Scope>(execution, admission)
        }
        pub fn begin_projected_application_read_attempt<'scope, Operation, Input, Scope>(
            &self,
            phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'scope>,
            admission: WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
            projection: WorthQueryApplicationOperationInvariantProjectionSnapshot<
                Schema,
                Operation,
            >,
            allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
        ) -> Result<
            WorthQueryApplicationReadAttempt<
                'scope,
                'scope,
                Schema,
                Operation,
                Input,
                Scope,
                WorthQueryProjectedApplicationMutation,
            >,
            WorthQueryApplicationAttemptDenial,
        > {
            self.inner
                .begin_projected_application_read_attempt::<Operation, Input, Scope>(
                    phase,
                    admission,
                    projection,
                    allocation_policy,
                )
        }

        pub fn durable_dispatch_custody(
            &self,
            correlation_token: &[u8; 32],
        ) -> Option<
            crate::domain_computation::application_aftermath::dispatch_journal::QueryDispatchCustody,
        >{
            self.inner.durable_dispatch_custody(correlation_token)
        }
    }
}
