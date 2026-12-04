use crate::domain_computation::authorization::operation_admission::capability_admission::preparation::observation::admitted_access::AdmittedCapabilityAccessRuntimeExt as _;
use worth_foundational::facade::AspectValue;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityRequest;
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::identity::EntityId;

use super::super::capability_registry::WorthQueryInstalledCapabilityPlan;
use super::super::WorthQueryAdmittedApplicationCapabilityAccess;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;

pub fn selected_elevation_entity<Schema, Capability, Operation, Input>(
    access: &WorthQueryAdmittedApplicationCapabilityAccess<Schema, Capability, Operation, Input>,
    installed: &WorthQueryInstalledCapabilityPlan,
) -> Option<EntityId>
where
    Input: ApplicationCapabilityRequest<Schema, Capability>,
{
    let lifecycle = installed.contract().elevation().definition()?.lifecycle();
    access.resolved_context_entity(lifecycle.elevation_slot())
}

pub fn selected_review_entity<Schema, Capability, Operation, Input>(
    access: &WorthQueryAdmittedApplicationCapabilityAccess<Schema, Capability, Operation, Input>,
    installed: &WorthQueryInstalledCapabilityPlan,
) -> Option<EntityId>
where
    Input: ApplicationCapabilityRequest<Schema, Capability>,
{
    let lifecycle = installed.contract().elevation().definition()?.lifecycle();
    access.resolved_context_entity(lifecycle.review_slot())
}

pub fn resolve_elevation_identity<Schema, Capability, Operation, Input>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    access: &WorthQueryAdmittedApplicationCapabilityAccess<Schema, Capability, Operation, Input>,
    capability_identity: [u8; 32],
    installed: &WorthQueryInstalledCapabilityPlan,
    value: &AspectValue,
) -> Result<
    Option<EntityId>,
    worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial,
>
where
    Schema: ApplicationSchema,
    Input: ApplicationCapabilityRequest<Schema, Capability>,
{
    Ok(access
        .with_exact_observation(execution, runtime, |observation| {
            observation.resolve_elevation_identity(
                execution,
                capability_identity,
                installed,
                value.clone(),
            )
        })?
        .and_then(Result::ok))
}

pub fn resolve_review_identity<Schema, Capability, Operation, Input>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    access: &WorthQueryAdmittedApplicationCapabilityAccess<Schema, Capability, Operation, Input>,
    capability_identity: [u8; 32],
    installed: &WorthQueryInstalledCapabilityPlan,
    value: &AspectValue,
) -> Result<
    Option<EntityId>,
    worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial,
>
where
    Schema: ApplicationSchema,
    Input: ApplicationCapabilityRequest<Schema, Capability>,
{
    Ok(access
        .with_exact_observation(execution, runtime, |observation| {
            observation.resolve_review_identity(
                execution,
                capability_identity,
                installed,
                value.clone(),
            )
        })?
        .and_then(Result::ok))
}
