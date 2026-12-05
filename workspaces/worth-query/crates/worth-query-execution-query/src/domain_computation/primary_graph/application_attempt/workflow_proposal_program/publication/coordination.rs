use crate::domain_computation::primary_graph::application_attempt::provider_execution::phase::prepared::entry_custody::specialized::InstalledAdmission;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_installation::facade::ApplicationSchema;
use super::super::super::WorthQueryApplicationIdempotencyBinding;
use super::super::super::WorthQueryApplicationIdempotencyResolution;
use crate::domain_computation::primary_graph::workflow::proposal::derive_workflow_proposal_context_identity;
use crate::domain_computation::primary_graph::WorthQueryAdmittedApplicationOperation;
use worth_query_execution_runtime::facade::WorthQueryApplicationIdempotencyResolutionDenial;
use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    #[allow(clippy::too_many_arguments)]
    pub fn resolve_workflow_proposal_replay<Operation, Input, Scope>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        admission: &WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
        instance: PublishedWorkflowInstanceRef,
    ) -> Result<Option<WorkflowProposalOutcome>, WorthQueryApplicationIdempotencyResolutionDenial>
    where
        Input: Clone + Send + Sync + 'static,
    {
        let context_identity = derive_workflow_proposal_context_identity(instance.entity_id());
        let resolution = self
            .resolve_admitted_application_idempotency_with_request(
                execution,
                admission,
                idempotency.bind_workflow_proposal_context(&context_identity),
            )?
            .into_resolution();
        let outcome = match resolution {
            WorthQueryApplicationIdempotencyResolution::RecoveredCommitted(receipt) => {
                WorkflowProposalOutcome::RecoveredCommitted(receipt)
            }
            WorthQueryApplicationIdempotencyResolution::ReleasedOriginal(_) => WorkflowProposalOutcome::Application(WorthQueryApplicationUncommitted::Denied(crate::domain_computation::primary_graph::WorthQueryApplicationCommitDenial::original_effect_released())),
            WorthQueryApplicationIdempotencyResolution::Unseen => return Ok(None),
            WorthQueryApplicationIdempotencyResolution::ProductUnpublished(owner) => {
                WorkflowProposalOutcome::Application(
                    WorthQueryApplicationUncommitted::ProductUnpublished(owner),
                )
            }
            WorthQueryApplicationIdempotencyResolution::ProductPreparationPending(owner) => {
                WorkflowProposalOutcome::Application(
                    WorthQueryApplicationUncommitted::ProductPreparationPending(owner),
                )
            }
            WorthQueryApplicationIdempotencyResolution::IntentDrift => {
                WorkflowProposalOutcome::Application(WorthQueryApplicationUncommitted::Denied(
                    super::super::super::WorthQueryApplicationCommitDenial::idempotency_intent_drift(),
                ))
            }
        };
        Ok(Some(outcome))
    }

    pub fn compare_and_commit_workflow_proposal<Operation: 'static, Input, Scope>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,

        prepared: PreparedWorkflowProposal<Schema, Operation, Input, Scope>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
    ) -> WorkflowProposalOutcome
    where
        Input: Clone + Send + Sync + 'static,
    {
        if let Err(cause) = execution_request_for(phase, &self.product_runtime) {
            return WorkflowProposalOutcome::Application(
                worth_query_execution_contracts::facade::WorthQueryAdvancementDenial::from(cause)
                    .into_commit_outcome()
                    .landed()
                    .expect_err("a foreign phase cannot commit"),
            );
        }
        let PreparedWorkflowProposal {
            program,
            program_revision,
            transition_identity_locator,
            proposal_identity_locator,
            proposal_node_path_locator,
            proposal_context_identity,
            instance,
            operation,
            input_type,
            input_identity,
            source_identity,
            captured_identity,
            progress_update,
        } = prepared;
        self.settle_installed_lifecycle(
            execution,
            phase,
            program,
            idempotency
                .bind_workflow_proposal_context(&proposal_context_identity)
                .bind_workflow_captured_inputs(captured_identity),
            &program_revision,
            InstalledAdmission::PresentFirst,
            |outcome| {
        let context = ProjectionContext {
            transition_identity_locator,
            proposal_identity_locator,
            proposal_node_path_locator,
            instance,
            operation,
            input_type,
            input_identity,
            source_identity,
        };
        let projected = match outcome.landed() {
            Ok(crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationLandedCommit::Live { receipt }) => project(receipt, context),
            Ok(crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationLandedCommit::Recovered(receipt)) => return WorkflowProposalOutcome::RecoveredCommitted(receipt),
            Err(uncommitted) => WorkflowProposalOutcome::Application(uncommitted),
        };
        if let (Some(progress_update), WorkflowProposalOutcome::Published(performed)) =
            (progress_update, &projected)
        {
            let committed_revision = performed.receipt().commit_reference().version_id;
            let progress_key = progress_update.key();
            let _ = self
                .primary_provider
                .graph_ref()
                .with_workflow_instance_progress_mut(progress_key, |retention| {
                    progress_update.apply(
                        retention,
                        committed_revision,
                        performed.transition(),
                        None,
                    )
                });
        }
        projected
            },
        )
    }
}
