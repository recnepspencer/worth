use crate::domain_computation::primary_graph::application_attempt::provider_execution::phase::prepared::entry_custody::specialized::InstalledAdmission;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_execution_attempt::facade::domain_computation::primary_graph::application_attempt::workflow_instance_program::publication::*;
use crate::domain_computation::primary_graph::WorthQueryAdvancementDenialCommitExt as _;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_installation::facade::ApplicationSchema;

use super::super::WorthQueryApplicationIdempotencyBinding;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    pub fn compare_and_commit_workflow_instance_start<Operation: 'static, Input, Scope>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,

        prepared: PreparedWorkflowInstanceStart<Schema, Operation, Input, Scope>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
    ) -> WorkflowInstanceStartOutcome
    where
        Input: Clone + Send + Sync + 'static,
    {
        if let Err(cause) = execution_request_for(phase, &self.product_runtime) {
            return WorkflowInstanceStartOutcome::Application(
                worth_query_execution_contracts::facade::WorthQueryAdvancementDenial::from(cause)
                    .into_commit_outcome()
                    .landed()
                    .expect_err("a foreign phase cannot commit"),
            );
        }
        let worth_query_execution_attempt::facade::domain_computation::primary_graph::application_attempt::workflow_instance_program::publication::PreparedWorkflowInstanceStartCommitParts {
            program,
            program_revision,
            definition,
            definition_content_identity,
            discovery_intent,
            instance_identity_locator,
            start_path,
            supersession,
        } = prepared.into_commit_parts(phase);
        self.settle_installed_lifecycle(
            execution,
            phase,
            program,
            idempotency.bind_workflow_instance(discovery_intent.intent_identity()),
            &program_revision,
            InstalledAdmission::PresentFirst,
            |outcome| {
        match outcome.landed() {
            Ok(crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationLandedCommit::Live { receipt }) => project(
                receipt,
                definition_content_identity,
                definition,
                program_revision,
                discovery_intent.lookup_identity(),
                instance_identity_locator,
                start_path,
                ),
            Ok(crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationLandedCommit::Recovered(receipt)) => WorkflowInstanceStartOutcome::RecoveredCommitted(receipt),
            Err(uncommitted) => match supersession {
                Some(supersession) => supersession
                    .outcome(uncommitted)
                    .unwrap_or_else(WorkflowInstanceStartOutcome::Application),
                None => WorkflowInstanceStartOutcome::Application(uncommitted),
            },
        }
            },
        )
    }
}
