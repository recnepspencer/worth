use crate::domain_computation::primary_graph::application_attempt::provider_execution::phase::prepared::entry_custody::specialized::InstalledAdmission;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_installation::facade::ApplicationSchema;
use super::super::super::WorthQueryApplicationIdempotencyBinding;
use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    pub fn compare_and_commit_workflow_definition_publication<Operation: 'static, Input, Scope>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,

        prepared: PreparedWorkflowDefinitionPublication<Schema, Operation, Input, Scope>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
    ) -> WorkflowDefinitionPublicationOutcome
    where
        Input: Clone + Send + Sync + 'static,
    {
        let (
            program,
            program_revision,
            content_identity,
            content_identity_locator,
            workflow_intent_identity,
        ) = prepared.into_parts();
        self.settle_installed_lifecycle(
            execution,
            phase,
            program,
            idempotency.bind_workflow_definition(&workflow_intent_identity),
            &program_revision,
            InstalledAdmission::ReadmitFirst,
            |outcome| {
        match outcome.landed() {
            Ok(crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationLandedCommit::Live { receipt }) => project_published(
                receipt,
                content_identity,
                &content_identity_locator,
                ),
            Ok(crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationLandedCommit::Recovered(receipt)) => WorkflowDefinitionPublicationOutcome::RecoveredCommitted(receipt),
            Err(uncommitted) => WorkflowDefinitionPublicationOutcome::Application(uncommitted),
        }
            },
        )
    }
}
