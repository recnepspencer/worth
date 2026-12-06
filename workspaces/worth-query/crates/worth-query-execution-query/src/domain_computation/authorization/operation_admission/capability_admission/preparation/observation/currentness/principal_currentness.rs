//! Retain capability admission's current principal before evaluating branch grants.
use super::{
    denial, AuthorizationRefusal, PreparedCapabilityAdmission,
    WorthQueryOperationAuthorizationDenial, WorthQueryOperationAuthorizationDenialKind,
    WorthQueryPrimaryPrincipalBindingLayout,
};
use crate::domain_computation::authorization::WorthQueryPrincipalCurrentnessDependency;
use crate::domain_computation::primary_graph::validate_freshness_at_snapshot;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityRequest;
use worth_query_declaration::facade::authentication::WorthQueryExternalPrincipalIdentityBinding;
use worth_query_execution_attempt::facade::ports::AuthenticatedPrincipalInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_installation::facade::ApplicationScalarValueBinding;

pub(super) struct CurrentPrincipalObservation {
    pub(super) branch_layout: Option<WorthQueryPrimaryPrincipalBindingLayout>,
    pub(super) dependency: WorthQueryPrincipalCurrentnessDependency,
}

pub(super) fn capture_current_principal<Schema, Principal, Identity, Capability, Operation, Input>(
    prepared: &PreparedCapabilityAdmission<
        '_,
        Schema,
        Principal,
        Identity,
        Capability,
        Operation,
        Input,
    >,
) -> Result<CurrentPrincipalObservation, WorthQueryOperationAuthorizationDenial>
where
    Input: ApplicationCapabilityRequest<Schema, Capability>,
{
    if let Some(dependency) = WorthQueryPrincipalCurrentnessDependency::capture_global(
        prepared.graph_work().identity(),
        prepared.principal(),
    ) {
        return Ok(CurrentPrincipalObservation {
            branch_layout: None,
            dependency,
        });
    }
    let graph = prepared.runtime().primary_graph().ok_or_else(|| {
        denial::authorization_denial(
            WorthQueryOperationAuthorizationDenialKind::Refused(
                AuthorizationRefusal::ForeignRuntime,
            ),
            prepared.capability().contract().operation(),
        )
    })?;
    let layout = graph
        .layout()
        .principal_binding(prepared.principal().binding())
        .cloned()
        .ok_or_else(|| denial::stale_principal(prepared.principal().binding()))?;
    let dependency = WorthQueryPrincipalCurrentnessDependency::capture(
        prepared.graph_work().identity(),
        prepared.principal(),
        &layout,
    );
    Ok(CurrentPrincipalObservation {
        branch_layout: Some(layout),
        dependency,
    })
}

pub(super) fn validate_principal_freshness<
    Schema,
    Principal,
    Identity,
    Capability,
    Operation,
    Input,
>(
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
    relational: &worth_relational::facade::runtime::RelationalRuntime,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
) -> Result<(), WorthQueryOperationAuthorizationDenial>
where
    Input: ApplicationCapabilityRequest<Schema, Capability>,
{
    let Some(branch_layout) = &principal.branch_layout else {
        let binding = prepared.principal().binding();
        return principal
            .dependency
            .remains_current_in(execution, relational, snapshot)
            .map_err(|cause| denial::authorization_denial(cause, binding))?
            .then_some(())
            .ok_or_else(|| denial::stale_principal(binding));
    };
    let expected = WorthQueryExternalPrincipalIdentityBinding::encode(
        prepared.principal().external_identity(),
    )
    .map_err(|cause| {
        WorthQueryOperationAuthorizationDenial::principal_encoding_rejected(
            prepared.principal().binding(),
            cause,
        )
    })?;
    validate_freshness_at_snapshot(
        execution,
        relational,
        snapshot,
        prepared.principal(),
        branch_layout,
        &expected,
    )
    .map_err(|cause| {
        match cause.kind() {
        // A stopped re-read (work, deadline, cancellation) keeps its stop;
        // only a principal that no longer resolves is stale.
        worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionDenialKind::Stopped(
            stop,
        ) => denial::authorization_denial(
            WorthQueryOperationAuthorizationDenialKind::Stopped(stop),
            prepared.principal().binding(),
        ),
        worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionDenialKind::Refused(
            _,
        ) => denial::stale_principal(prepared.principal().binding()),
    }
    })
}
