use crate::domain_computation::primary_graph::application_attempt::provider_execution::phase::prepared::entry_custody::specialized::InstalledAdmission;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_installation::facade::ApplicationSchema;

use super::super::super::{
    WorthQueryApplicationIdempotencyBinding, WorthQueryApplicationUncommitted,
};
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;

pub use worth_query_execution_attempt::facade::domain_computation::primary_graph::application_attempt::workflow_definition_program::retirement::outcome::{
    PerformedWorkflowDefinitionRetirement, PreparedWorkflowDefinitionRetirement,
    WorkflowDefinitionRetirementOutcome,
};

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    pub fn compare_and_commit_workflow_definition_retirement<Operation: 'static, Input, Scope>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,

        prepared: PreparedWorkflowDefinitionRetirement<Schema, Operation, Input, Scope>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
    ) -> WorkflowDefinitionRetirementOutcome
    where
        Input: Clone + Send + Sync + 'static,
    {
        let (program, program_revision, definition, workflow_intent_identity) =
            prepared.into_commit_parts();
        self.settle_installed_lifecycle(
            execution,
            phase,
            program,
            idempotency.bind_workflow_definition(&workflow_intent_identity),
            &program_revision,
            InstalledAdmission::ReadmitFirst,
            |outcome| {
        let receipt = match outcome.landed() {
            Ok(crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationLandedCommit::Live { receipt }) => receipt,
            Ok(crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationLandedCommit::Recovered(receipt)) => return WorkflowDefinitionRetirementOutcome::RecoveredCommitted(receipt),
            Err(uncommitted) => {
                return WorkflowDefinitionRetirementOutcome::Application(uncommitted)
            }
        };
        WorkflowDefinitionRetirementOutcome::Retired(PerformedWorkflowDefinitionRetirement::from_commit(
            definition, receipt
        ))
            },
        )
    }
}
