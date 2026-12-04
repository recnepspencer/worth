use super::super::operation_progression::progress_capability_operation;
use super::super::operation_progression::WorthQueryCapabilityOperationProgression;
use super::super::WorthQueryAdmittedApplicationCapabilityAccess;
use super::super::WorthQueryAdmittedApplicationOperation;
use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityRequest;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityRevocationRequest;
use worth_query_declaration::facade::application_schema::TypedMutationPreconditions;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;
use worth_query_installation::facade::WorthQueryOperationTouchScope;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    pub fn authorize_capability_revocation<Capability, Operation, Input>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        access: WorthQueryAdmittedApplicationCapabilityAccess<Schema, Capability, Operation, Input>,
        capability: &WorthQueryInstalledApplicationCapability<Schema, Capability, Operation, Input>,
        operation: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
        preconditions: TypedMutationPreconditions<
            Schema,
            Operation,
            <Input as ApplicationCapabilityRequest<Schema, Capability>>::Scope,
        >,
    ) -> Result<
        WorthQueryAdmittedApplicationOperation<
            Schema,
            Operation,
            Input,
            <Input as ApplicationCapabilityRequest<Schema, Capability>>::Scope,
        >,
        WorthQueryOperationAuthorizationDenial,
    >
    where
        Operation:
            worth_query_declaration::facade::application_schema::ApplicationOperationMarkerIdentity<
                Schema,
            >,
        Input: ApplicationCapabilityRequest<Schema, Capability>
            + ApplicationCapabilityRevocationRequest<Schema, Capability>,
    {
        let execution = match execution_request_for(phase, &self.product_runtime) {
            Ok(execution) => execution,
            Err(_) => return Err(worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial::new(worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Refused(AuthorizationRefusal::ForeignPhase), "phase-custody")),
        };
        self.authorize_capability_revocation_with_request(
            &execution,
            access,
            capability,
            operation,
            preconditions,
        )
    }

    pub fn authorize_capability_revocation_with_request<Capability, Operation, Input>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        access: WorthQueryAdmittedApplicationCapabilityAccess<Schema, Capability, Operation, Input>,
        capability: &WorthQueryInstalledApplicationCapability<Schema, Capability, Operation, Input>,
        operation: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
        preconditions: TypedMutationPreconditions<
            Schema,
            Operation,
            <Input as ApplicationCapabilityRequest<Schema, Capability>>::Scope,
        >,
    ) -> Result<
        WorthQueryAdmittedApplicationOperation<
            Schema,
            Operation,
            Input,
            <Input as ApplicationCapabilityRequest<Schema, Capability>>::Scope,
        >,
        WorthQueryOperationAuthorizationDenial,
    >
    where
        Operation:
            worth_query_declaration::facade::application_schema::ApplicationOperationMarkerIdentity<
                Schema,
            >,
        Input: ApplicationCapabilityRequest<Schema, Capability>
            + ApplicationCapabilityRevocationRequest<Schema, Capability>,
    {
        let projection = access
            .capability_input()
            .capability_revocation_target()
            .map_err(|denial| rejected(denial.subject()))?;
        let installed = self
            .authorization
            .capability_plan(capability)
            .ok_or_else(|| rejected(capability.contract().name()))?;
        let revocation = installed
            .delegation()
            .revocation
            .as_ref()
            .ok_or_else(|| rejected(capability.contract().name()))?;
        validate_operation::<Operation, Input>(revocation, operation)?;
        validate_selector(projection.target(), capability, &revocation.identity)?;
        let required_field_touch = operation
            .contracts()
            .touches()
            .scopes()
            .iter()
            .find_map(|scope| match scope {
                WorthQueryOperationTouchScope::WriteField(scope) => Some(scope.clone()),
                _ => None,
            })
            .ok_or_else(|| rejected(operation.operation()))?;
        let budget = operation
            .contracts()
            .capability_revocation_proposal_canonical_work_budget()
            .ok_or_else(|| rejected(operation.operation()))?;
        let resource = match capability.contract().target().resource_path().root_slot() {
            Some(slot) => access
                .resolved_context_entity(slot)
                .ok_or_else(|| rejected(slot.slot()))?,
            None => access.resource_entity_id(),
        };
        let (proposal_identity, work) = proposal_identity(
            *capability.identity().bytes(),
            resource,
            installed.grant_kind(),
            installed.delegation().resource.relation_kind(),
            projection.target(),
            &revocation.revoked_status.0,
            &installed.delegation().active_status.1,
            &revocation.revoked_status.1,
            budget,
        )?;
        let identity_value = projection.target().value().clone();
        let target_entity = projection.target().entity().to_owned();
        let admitted = progress_capability_operation(
            execution,
            self,
            access,
            operation,
            preconditions,
            WorthQueryCapabilityOperationProgression::CapabilityRevocation,
        )?;
        admitted.bind_capability_revocation(
            WorthQueryCapabilityRevocationBinding {
                proposal_identity,
                required_field_touch,
                target_kind: installed.grant_kind(),
                target_entity,
                resource,
                resource_relation: installed.delegation().resource.relation_kind(),
                identity: revocation.identity.clone(),
                identity_value,
                status: revocation.revoked_status.0.clone(),
                active: installed.delegation().active_status.1.clone(),
                revoked: revocation.revoked_status.1.clone(),
            },
            work,
        )
    }
}
