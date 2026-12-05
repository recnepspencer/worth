//! Each writer retains its own typed authorization at the shared effect boundary.
use super::*;
impl<S> CommitPreparedCoupledWriter<'_, S> {
    pub fn authorize(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
        coordination: &crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'_>,
    ) -> Result<(), worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial>
    {
        self.custody
            .authority
            .authorize(execution, application, coordination)
    }
}
