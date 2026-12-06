//! Exact-snapshot currentness observation for one prepared capability admission.
use crate::domain_computation::authorization::delegation_admission::WorthQueryCapabilityObservationPosture;
use crate::domain_computation::authorization::fork_ceiling::GovernedCapabilityObservation;
use worth_query_execution_attempt::facade::ports::AuthenticatedPrincipalInternalPort as _;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
mod approval_currentness;
use approval_currentness::{
    validate_approval_lifecycle, validate_approval_support, validate_approved_use,
};

use worth_query_declaration::facade::application_capability::ApplicationCapabilityRequest;
use worth_query_installation::facade::ApplicationSchema;

use super::request_resolution::resolve_capability_request;
use super::{ObservedCapabilityAdmission, ObservedSeal, WorthQueryResolvedCapabilityRequest};
use crate::domain_computation::authorization::capability_observation::WorthQueryObservedCapabilityDecision;
use crate::domain_computation::authorization::retained_capability_request::WorthQueryRetainedCapabilityRequest;
use crate::domain_computation::primary_graph::{
    WorthQueryApprovedElevation, WorthQueryPrimaryPrincipalBindingLayout,
    WorthQueryPrincipalResolutionMode,
};
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind;
use worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial;

use super::super::PreparedCapabilityAdmission;

mod denial;
mod observation_context;
mod principal_currentness;
pub use observation_context::WorthQueryCurrentCapabilityObservation;
use principal_currentness::{
    capture_current_principal, validate_principal_freshness, CurrentPrincipalObservation,
};

struct CurrentCapabilityObservationAxes<'observation> {
    session: crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity,
    relational: &'observation worth_relational::facade::runtime::RelationalRuntime,
    snapshot: &'observation worth_relational::facade::snapshots::SnapshotHandle,
    bridge: &'observation worth_runtime_bridge::facade::BridgeAuthorizationRuntime,
    installed: &'observation crate::domain_computation::authorization::capability_registry::WorthQueryInstalledCapabilityPlan,
    request: &'observation WorthQueryRetainedCapabilityRequest,
    sample: &'observation crate::domain_computation::authorization::WorthQueryRuntimeTimeSample,
}

struct RelationalCapabilityObservation<Schema, Scope> {
    resolved: WorthQueryResolvedCapabilityRequest<Schema, Scope>,
    revalidation: WorthQueryRetainedCapabilityRequest,
    observed: WorthQueryObservedCapabilityDecision,
}

pub fn observe_and_admit<'a, Schema, Principal, PrincipalIdentity, Capability, Operation, Input>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    mut prepared: PreparedCapabilityAdmission<
        'a,
        Schema,
        Principal,
        PrincipalIdentity,
        Capability,
        Operation,
        Input,
    >,
) -> Result<
    ObservedCapabilityAdmission<
        'a,
        Schema,
        Principal,
        PrincipalIdentity,
        Capability,
        Operation,
        Input,
    >,
    WorthQueryOperationAuthorizationDenial,
>
where
    Schema: ApplicationSchema,
    Input: ApplicationCapabilityRequest<Schema, Capability>,
{
    validate_approval_lifecycle(&prepared)?;
    let principal = capture_current_principal(&prepared)?;
    super::super::selector_indexes::prepare(
        execution,
        prepared.runtime(),
        prepared.graph_work(),
        prepared.projection(),
        prepared.capability().contract().operation(),
        principal
            .branch_layout
            .as_ref()
            .map(WorthQueryPrimaryPrincipalBindingLayout::selector_index),
    )?;
    let observation = observe_relational_truth(execution, &prepared, &principal)?;
    validate_admission(&prepared, &observation)?;
    prepared.record_admission_decisions();
    Ok(finish_admission(prepared, principal, observation))
}

fn observe_relational_truth<Schema, Principal, Identity, Capability, Operation, Input>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    prepared: &PreparedCapabilityAdmission<
        '_,
        Schema,
        Principal,
        Identity,
        Capability,
        Operation,
        Input,
    >,
    principal: &CurrentPrincipalObservation,
) -> Result<
    RelationalCapabilityObservation<
        Schema,
        <Input as ApplicationCapabilityRequest<Schema, Capability>>::Scope,
    >,
    WorthQueryOperationAuthorizationDenial,
>
where
    Schema: ApplicationSchema,
    Input: ApplicationCapabilityRequest<Schema, Capability>,
{
    use crate::domain_computation::provider_session::ManagedGraphWorkSessionPrimaryExt;
    let foreign_lease = || {
        WorthQueryOperationAuthorizationDenial::new(
        worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Refused(
            worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind::ForeignRuntime,
        ),
        prepared.capability().contract().name(),
    )
    };
    let snapshot = prepared
        .graph_work()
        .mutation_snapshot()
        .ok_or_else(foreign_lease)?
        .clone();
    let handle = prepared
        .graph_work()
        .mutation_handle()
        .ok_or_else(foreign_lease)?
        .clone();
    let resolution = prepared
        .runtime()
        .primary_graph()
        .unwrap()
        .retain_entity_resolution_context();
    let (resolved, mut revalidation) = handle.with_runtime(execution, |relational| {
        validate_principal_freshness(execution, prepared, principal, relational, &snapshot)?;
        let truth = resolution
            .at_snapshot(
                relational,
                &snapshot,
                WorthQueryPrincipalResolutionMode::Ordinary,
            )
            .map_err(|cause| {
                WorthQueryOperationAuthorizationDenial::capability_resolution_rejected(
                    prepared.capability().contract().name(),
                    cause,
                )
            })?;
        let resolved = resolve_capability_request(
            execution,
            &truth,
            &prepared.runtime().installed_schema,
            prepared.projection(),
        )?;
        let revalidation = WorthQueryRetainedCapabilityRequest::capture(
            *prepared.capability().identity().bytes(),
            prepared.principal().principal_entity_id(),
            prepared.projection(),
            &resolved,
        );
        Ok((resolved, revalidation))
    })?;
    if let Some(context) = &prepared.workflow_actor {
        if !context.matches_request(
            prepared.runtime().authority_identity().as_u64(),
            prepared
                .graph_work()
                .mutation_product()
                .unwrap()
                .product_branch(),
            prepared.capability().contract().operation(),
            prepared.capability().contract().name(),
            prepared.capability().contract().capability_type(),
        ) {
            return Err(denial::authorization_denial(
                WorthQueryOperationAuthorizationDenialKind::Refused(
                    AuthorizationRefusal::WorkflowActorSourceInvalid,
                ),
                prepared.capability().contract().name(),
            ));
        }
        let requirement = prepared
            .installed()
            .rules()
            .iter()
            .find_map(|rule| rule.recorded_actor().map(|(requirement, _)| requirement));
        if let Some(requirement) = requirement {
            let actor = context
                .observe(
                    execution,
                    &handle,
                    &snapshot,
                    prepared.runtime().primary_graph().unwrap().layout(),
                    resolved.resource_entity_id(),
                    requirement,
                    &prepared.request_scope,
                )
                .map_err(WorthQueryOperationAuthorizationDenial::workflow_actor_native)?;
            revalidation.recorded_actor = Some(std::sync::Arc::new(actor));
        }
    }
    handle.with_runtime(execution, |relational| {
        validate_approval_support(execution, prepared, relational, &snapshot)?;
        let observation =
            WorthQueryCurrentCapabilityObservation::from_axes(CurrentCapabilityObservationAxes {
                session: prepared.graph_work().identity(),
                relational,
                snapshot: &snapshot,
                bridge: prepared.runtime().authorization.bridge(),
                installed: prepared.installed(),
                request: &revalidation,
                sample: prepared.sample(),
            });
        let observed = observation.observe_governed_capability(
            execution,
            prepared.runtime(),
            WorthQueryCapabilityObservationPosture::Active,
            None,
            prepared
                .approved()
                .map(WorthQueryApprovedElevation::support_decision),
        )?;

        Ok(RelationalCapabilityObservation {
            resolved,
            revalidation,
            observed,
        })
    })
}

fn validate_admission<Schema, Principal, Identity, Capability, Operation, Input>(
    prepared: &PreparedCapabilityAdmission<
        '_,
        Schema,
        Principal,
        Identity,
        Capability,
        Operation,
        Input,
    >,
    observed: &RelationalCapabilityObservation<
        Schema,
        <Input as ApplicationCapabilityRequest<Schema, Capability>>::Scope,
    >,
) -> Result<(), WorthQueryOperationAuthorizationDenial>
where
    Schema: ApplicationSchema,
    Input: ApplicationCapabilityRequest<Schema, Capability>,
{
    validate_approved_use(prepared, observed)?;
    crate::domain_computation::authorization::admission::admit_request(
        &prepared.request_scope,
        prepared.capability().contract().operation(),
    )?;
    if prepared.principal().is_expired() {
        return Err(denial::authorization_denial(
            WorthQueryOperationAuthorizationDenialKind::Refused(
                AuthorizationRefusal::ExpiredAuthentication,
            ),
            prepared.principal().binding(),
        ));
    }
    Ok(())
}

fn finish_admission<'a, Schema, Principal, Identity, Capability, Operation, Input>(
    prepared: PreparedCapabilityAdmission<
        'a,
        Schema,
        Principal,
        Identity,
        Capability,
        Operation,
        Input,
    >,
    principal: CurrentPrincipalObservation,
    observed: RelationalCapabilityObservation<
        Schema,
        <Input as ApplicationCapabilityRequest<Schema, Capability>>::Scope,
    >,
) -> ObservedCapabilityAdmission<'a, Schema, Principal, Identity, Capability, Operation, Input>
where
    Input: ApplicationCapabilityRequest<Schema, Capability>,
{
    let authorization = observed
        .observed
        .into_retained_authorization(principal.dependency);
    ObservedCapabilityAdmission {
        prepared,
        resolved: observed.resolved,
        authorization,
        _seal: ObservedSeal,
    }
}
