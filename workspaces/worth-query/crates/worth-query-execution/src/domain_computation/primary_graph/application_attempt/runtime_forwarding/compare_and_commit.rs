use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use crate::facade::primary_graph::CommitPlan;
use worth_query_execution_query::facade::primary_graph::application_attempt::{
    WorthQueryApplicationCommitOutcome, WorthQueryApplicationEffectProgram,
    WorthQueryApplicationIdempotencyBinding,
};
use worth_query_installation::facade::ApplicationSchema;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn compare_and_commit<Operation: 'static, Input, Scope>(
        &self,
        program: WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope>,
        plan: CommitPlan<'_, Schema>,
        allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> WorthQueryApplicationCommitOutcome
    where
        Input: Clone + Send + Sync + 'static,
    {
        self.inner
            .compare_and_commit(program, plan, allocation_policy)
    }
}

#[allow(unused_imports, dead_code)]
mod domain_computation_primary_graph_application_attempt_provider_execution_external_dispatch_cleanup_dispatch {
    use crate::domain_computation::primary_graph::WorthQueryApplicationManagedCleanupReceipt as Receipt;
    use crate::domain_computation::primary_graph::WorthQueryCleanupDispatchDenial as Denial;
    use worth_query_execution_attempt::facade::domain_computation::primary_graph::application_attempt::provider_execution::external_dispatch::*;
    use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
    use worth_query_installation::facade::ApplicationSchema;
    use crate::domain_computation::application_aftermath::WorthQueryExternalEffectDispatch;
    use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
    use crate::domain_computation::primary_graph::product_operation::context::WorthQuerySelectedProductOperation;
    impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
        pub fn resume_cleanup_original_dispatch<'a>(
            &self,
            phase: &WorthQueryAdvancementPhase<'_>,
            receipt: &'a mut Receipt,
            request: &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
        ) -> Result<Option<&'a WorthQueryExternalEffectDispatch>, Denial> {
            self.inner
                .resume_cleanup_original_dispatch(phase, receipt, request)
        }
    }
}
