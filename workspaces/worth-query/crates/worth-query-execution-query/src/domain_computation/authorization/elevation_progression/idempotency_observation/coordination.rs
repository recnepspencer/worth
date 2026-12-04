use super::super::operation_role::installed_lifecycle_owner;
use super::*;
use crate::domain_computation::authorization::operation_progression::progress_capability_operation;
use crate::domain_computation::authorization::operation_progression::WorthQueryCapabilityOperationProgression;
use crate::domain_computation::authorization::WorthQueryAdmittedApplicationCapabilityAccess;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::primary_graph::WorthQueryApplicationIdempotencyBinding;
use crate::domain_computation::primary_graph::WorthQueryApplicationIdempotencyResolution;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityRequest;
use worth_query_declaration::facade::application_schema::ApplicationOperationMarkerIdentity;
use worth_query_declaration::facade::application_schema::TypedMutationPreconditions;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as Refusal;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_execution_runtime::facade::WorthQueryApplicationIdempotencyResolutionDenial as Denial;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial;
use worth_query_installation::facade::ApplicationSchema;
use worth_query_installation::facade::WorthQueryInstalledApplicationOperation;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Resolves original meaning after fresh capability authorization. No operation
    /// admission or successor-stage authority escapes this observation entrance.
    pub fn resolve_capability_lifecycle_idempotency<Capability, Operation, Input>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        access: WorthQueryAdmittedApplicationCapabilityAccess<Schema, Capability, Operation, Input>,
        operation: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
        preconditions: TypedMutationPreconditions<Schema, Operation, Input::Scope>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
    ) -> Result<WorthQueryApplicationIdempotencyResolution, Denial>
    where
        Operation: ApplicationOperationMarkerIdentity<Schema>,
        Input: ApplicationCapabilityRequest<Schema, Capability> + Clone + Send + Sync + 'static,
    {
        access
            .refuse_stale_incarnation(self)
            .map_err(Denial::from_authorization)?;
        let authorize = |kind| {
            Denial::from_authorization(WorthQueryOperationAuthorizationDenial::new(
                WorthQueryOperationAuthorizationDenialKind::Refused(kind),
                operation.operation(),
            ))
        };
        let execution = execution_request_for(phase, &self.product_runtime).map_err(|cause| {
            Denial::from_authorization(WorthQueryOperationAuthorizationDenial::foreign_phase(
                operation.operation(),
                cause,
            ))
        })?;
        let (_, _, role) = self
            .authorization
            .elevation_lifecycle_operation::<Schema, Operation>(
                operation.operation(),
                operation.input_type(),
            )
            .map_err(|()| authorize(Refusal::StaleInstalledOperation))?
            .ok_or_else(|| authorize(Refusal::ElevationLifecycleRoleMismatch))?;
        installed_lifecycle_owner(
            self,
            access.installed_capability_identity(),
            operation,
            role,
        )
        .map_err(Denial::from_authorization)?;
        // The admission stays local to this read. It has no predecessor binding
        // and cannot become a lifecycle program or a returned stage witness.
        let admission = progress_capability_operation(
            &execution,
            self,
            access,
            operation,
            preconditions,
            WorthQueryCapabilityOperationProgression::ElevationLifecycle,
        )
        .map_err(Denial::from_authorization)?;
        self.resolve_admitted_application_idempotency_with_request(
            &execution,
            &admission,
            idempotency,
        )
        .map(|read| read.into_resolution())
    }
}
