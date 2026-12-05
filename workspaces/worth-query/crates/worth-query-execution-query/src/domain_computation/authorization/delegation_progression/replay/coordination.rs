use super::super::super::operation_progression::progress_capability_operation;
use super::super::super::operation_progression::WorthQueryCapabilityOperationProgression;
use super::super::super::WorthQueryAdmittedApplicationCapabilityAccess;
use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::primary_graph::WorthQueryApplicationCommitOutcome;
use crate::domain_computation::primary_graph::WorthQueryApplicationIdempotencyBinding;
use crate::domain_computation::primary_graph::WorthQueryApplicationIdempotencyResolution;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityDelegationRequest;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityRequest;
use worth_query_declaration::facade::application_schema::ApplicationOperationMarkerIdentity;
use worth_query_declaration::facade::application_schema::TypedMutationPreconditions;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;
use worth_query_execution_runtime::facade::WorthQueryApplicationIdempotencyResolutionDenial;
use worth_query_installation::facade::ApplicationSchema;
use worth_query_installation::facade::WorthQueryInstalledApplicationCapability;
use worth_query_installation::facade::WorthQueryInstalledApplicationOperation;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// A denied fresh delegation may inspect one exact prior commit. A missing
    /// or drifted record never leaves this method as executable authority.
    pub fn replay_capability_delegation_after_fresh_denial<
        CommandCapability,
        TargetCapability,
        TargetOperation,
        TargetInput,
        Operation,
        Input,
    >(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        access: WorthQueryAdmittedApplicationCapabilityAccess<
            Schema,
            CommandCapability,
            Operation,
            Input,
        >,
        target: &WorthQueryInstalledApplicationCapability<
            Schema,
            TargetCapability,
            TargetOperation,
            TargetInput,
        >,
        operation: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
        preconditions: TypedMutationPreconditions<
            Schema,
            Operation,
            <Input as ApplicationCapabilityRequest<Schema, CommandCapability>>::Scope,
        >,
        idempotency: WorthQueryApplicationIdempotencyBinding,
    ) -> Result<
        Option<WorthQueryApplicationCommitOutcome>,
        WorthQueryApplicationIdempotencyResolutionDenial,
    >
    where
        Operation: ApplicationOperationMarkerIdentity<Schema>,
        Input: ApplicationCapabilityRequest<Schema, CommandCapability>
            + ApplicationCapabilityDelegationRequest<Schema, TargetCapability>
            + Clone
            + Send
            + Sync
            + 'static,
    {
        access
            .refuse_stale_incarnation(self)
            .map_err(WorthQueryApplicationIdempotencyResolutionDenial::from_authorization)?;
        let execution = match execution_request_for(phase, &self.product_runtime) {
            Ok(execution) => execution,
            Err(_) => return Err(worth_query_execution_runtime::facade::WorthQueryApplicationIdempotencyResolutionDenial::from_authorization(worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial::new(worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Refused(AuthorizationRefusal::ForeignPhase), "phase-custody"))),
        };
        self.replay_capability_delegation_after_fresh_denial_with_request(
            &execution,
            access,
            target,
            operation,
            preconditions,
            idempotency,
        )
    }

    pub fn replay_capability_delegation_after_fresh_denial_with_request<
        CommandCapability,
        TargetCapability,
        TargetOperation,
        TargetInput,
        Operation,
        Input,
    >(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        access: WorthQueryAdmittedApplicationCapabilityAccess<
            Schema,
            CommandCapability,
            Operation,
            Input,
        >,
        target: &WorthQueryInstalledApplicationCapability<
            Schema,
            TargetCapability,
            TargetOperation,
            TargetInput,
        >,
        operation: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
        preconditions: TypedMutationPreconditions<
            Schema,
            Operation,
            <Input as ApplicationCapabilityRequest<Schema, CommandCapability>>::Scope,
        >,
        idempotency: WorthQueryApplicationIdempotencyBinding,
    ) -> Result<
        Option<WorthQueryApplicationCommitOutcome>,
        WorthQueryApplicationIdempotencyResolutionDenial,
    >
    where
        Operation: ApplicationOperationMarkerIdentity<Schema>,
        Input: ApplicationCapabilityRequest<Schema, CommandCapability>
            + ApplicationCapabilityDelegationRequest<Schema, TargetCapability>
            + Clone
            + Send
            + Sync
            + 'static,
    {
        access
            .refuse_stale_incarnation(self)
            .map_err(WorthQueryApplicationIdempotencyResolutionDenial::from_authorization)?;
        let Some(installed) = self.authorization.capability_plan(target) else {
            return Ok(None);
        };
        if super::super::validate_activation_operation(installed, operation).is_err() {
            return Ok(None);
        }
        let Ok(proposed) = access.capability_input().delegation_request() else {
            return Ok(None);
        };
        let resolved = match access.with_exact_observation(execution, self, |observation| {
            observation.resolve_delegation_replay_target(execution, target, &proposed)
        }).map_err(WorthQueryApplicationIdempotencyResolutionDenial::from_authorization)? {
            Some(Ok(resolved)) => resolved,
            Some(Err(denial)) => match denial.kind() {
                worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Stopped(_) => {
                return Err(
                    WorthQueryApplicationIdempotencyResolutionDenial::from_authorization(denial),
                )
                }
                worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Refused(_) => return Ok(None),
            },
            None => return Ok(None),
        };
        let Ok(prepared) = super::super::binding::bind_activation(
            self, installed, &proposed, resolved, target, operation,
        ) else {
            return Ok(None);
        };
        let admission = match progress_capability_operation(
            execution,
            self,
            access,
            operation,
            preconditions,
            WorthQueryCapabilityOperationProgression::DelegationActivation,
        ) {
            Ok(admission) => admission,
            Err(denial) => match denial.kind() {
                worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Stopped(_) => {
                return Err(
                    WorthQueryApplicationIdempotencyResolutionDenial::from_authorization(denial),
                )
                }
                worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Refused(_) => return Ok(None),
            },
        };
        let Ok(admission) = prepared.finish(admission) else {
            return Ok(None);
        };
        let resolution = self
            .resolve_admitted_application_idempotency_with_request(
                execution,
                &admission,
                idempotency,
            )?
            .into_resolution();
        Ok(match resolution {
            WorthQueryApplicationIdempotencyResolution::ReleasedOriginal(_) => Some(WorthQueryApplicationCommitOutcome::Denied(crate::domain_computation::primary_graph::WorthQueryApplicationCommitDenial::original_effect_released())),
            WorthQueryApplicationIdempotencyResolution::ProductUnpublished(effects) => Some(
                WorthQueryApplicationCommitOutcome::ProductUnpublished(effects),
            ),
            WorthQueryApplicationIdempotencyResolution::ProductPreparationPending(pending) => {
                Some(WorthQueryApplicationCommitOutcome::ProductPreparationPending(pending))
            }
            WorthQueryApplicationIdempotencyResolution::RecoveredCommitted(receipt) => Some(
                WorthQueryApplicationCommitOutcome::RecoveredCommitted(receipt),
            ),
            WorthQueryApplicationIdempotencyResolution::IntentDrift
            | WorthQueryApplicationIdempotencyResolution::Unseen => None,
        })
    }
}
