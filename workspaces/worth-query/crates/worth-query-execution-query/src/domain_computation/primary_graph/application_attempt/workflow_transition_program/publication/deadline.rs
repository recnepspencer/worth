//! Publish an admitted deadline after resolving the caller's original key.

use super::PreparedWorkflowDeadline;
use crate::domain_computation::primary_graph::application_attempt::CommitPlan;
use worth_query_installation::facade::ApplicationSchema;
use {
    crate::domain_computation::primary_graph::{
        WorthQueryApplicationIdempotencyBinding, WorthQueryApplicationLandedCommit,
        WorthQueryApplicationUncommitted, WorthQueryCompleteApplicationReadSet,
        WorthQueryPrimaryGraphApplicationRuntime, WorthQueryProjectedApplicationMutation,
    },
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub(crate) fn commit_workflow_deadline<Operation: 'static, Input, Scope>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,
        reads: WorthQueryCompleteApplicationReadSet<
            Schema,
            Operation,
            Input,
            Scope,
            WorthQueryProjectedApplicationMutation,
        >,
        deadline: PreparedWorkflowDeadline,
        idempotency: WorthQueryApplicationIdempotencyBinding,
    ) -> Result<(WorthQueryApplicationLandedCommit, Option<String>), WorthQueryApplicationUncommitted>
    where
        Input: Clone + Send + Sync + 'static,
    {
        let (program, revision, identity, target) = deadline.into_publication(reads);
        let presented = self
            .installed_program_support()
            .ok_or_else(crate::domain_computation::primary_graph::WorthQueryApplicationCommitDenial::application_program_required)
            .and_then(|support| support.present_for_commit(&revision))
            .map_err(WorthQueryApplicationUncommitted::Denied)?;
        let landed = self
            .compare_and_commit(
                program,
                CommitPlan::ordinary(idempotency.bind_workflow_deadline(&identity))
                    .within_request(phase, execution)
                    .for_program_action(&presented),
                execution.allocation_policy(),
            )
            .landed()?;
        Ok((landed, target))
    }
}
