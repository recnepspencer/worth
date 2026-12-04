//! Publish an admitted deadline after resolving the caller's original key.

use super::PreparedWorkflowDeadline;
use crate::domain_computation::primary_graph::application_attempt::provider_execution::phase::prepared::entry_custody::specialized::InstalledAdmission;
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
        self.settle_installed_lifecycle(
            execution,
            phase,
            program,
            idempotency.bind_workflow_deadline(&identity),
            &revision,
            InstalledAdmission::PresentFirstWithinRequestBudget,
            |outcome| {
                let landed = outcome.landed()?;
                Ok((landed, target))
            },
        )
    }
}
