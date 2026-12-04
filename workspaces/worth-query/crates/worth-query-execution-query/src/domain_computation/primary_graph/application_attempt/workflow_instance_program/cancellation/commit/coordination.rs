use crate::domain_computation::primary_graph::application_attempt::provider_execution::phase::prepared::entry_custody::specialized::InstalledAdmission;
use worth_foundational::facade::AspectValue;
use worth_foundational::facade::InternedString;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_installation::facade::ApplicationSchema;
use super::super::super::super::WorthQueryApplicationIdempotencyBinding;
use worth_query_execution_attempt::facade::primary_graph::application_attempt::workflow_instance_program::cancellation::publication::PerformedWorkflowInstanceCancellation;
use worth_query_execution_attempt::facade::primary_graph::application_attempt::workflow_instance_program::cancellation::publication::PreparedWorkflowInstanceCancellation;
use worth_query_execution_attempt::facade::primary_graph::application_attempt::workflow_instance_program::cancellation::publication::WorkflowInstanceCancellationOutcome;
use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    pub fn compare_and_commit_workflow_instance_cancellation<Operation: 'static, Input, Scope>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,

        prepared: PreparedWorkflowInstanceCancellation<Schema, Operation, Input, Scope>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
    ) -> WorkflowInstanceCancellationOutcome
    where
        Input: Clone + Send + Sync + 'static,
    {
        if let Err(cause) = execution_request_for(phase, &self.product_runtime) {
            return WorkflowInstanceCancellationOutcome::Application(
                worth_query_execution_contracts::facade::WorthQueryAdvancementDenial::from(cause)
                    .into_commit_outcome()
                    .landed()
                    .expect_err("a foreign phase cannot commit"),
            );
        }
        let PreparedWorkflowInstanceCancellation {
            program,
            program_revision,
            instance,
            cancellation_identity,
            intent_identity,
            cancellation_identity_locator,
            performed,
        } = prepared;
        self.settle_installed_lifecycle(
            execution,
            phase,
            program,
            idempotency.bind_workflow_instance(&intent_identity),
            &program_revision,
            InstalledAdmission::PresentFirst,
            |outcome| {
        let receipt = match outcome.landed() {
            Ok(crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationLandedCommit::Live { receipt }) => receipt,
            Ok(crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationLandedCommit::Recovered(receipt)) => return WorkflowInstanceCancellationOutcome::RecoveredCommitted(receipt),
            Err(uncommitted) => {
                return WorkflowInstanceCancellationOutcome::Application(uncommitted)
            }
        };
        // The receipt must record this cancellation on this instance.
        let expected = AspectValue::String(InternedString::Raw(cancellation_identity));
        if receipt
            .committed_changes()
            .committed_field_values(instance.entity_id(), &[&cancellation_identity_locator])
            != Some(vec![expected])
        {
            return WorkflowInstanceCancellationOutcome::ProjectionDenied(receipt);
        }
        WorkflowInstanceCancellationOutcome::Cancelled(PerformedWorkflowInstanceCancellation {
            instance,
            receipt,
            performed,
        })
            },
        )
    }
}
