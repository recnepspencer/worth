//! Fresh shared-watch principal and capability admission.
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::{
    application_query::{
        ApplicationQueryBinding, ApplicationQueryParameterSet, ApplicationQueryScopeResolution,
    },
    application_schema::{
        ApplicationOperationMarkerIdentity, ApplicationSchema, ApplicationStructuredValueBinding,
    },
};
use worth_query_execution::facade::{
    application_contribution::WorthQueryAdvancementPhase,
    primary_graph::{
        WorthQueryAdmittedApplicationCapabilityAccess, WorthQueryApplicationEntityIdentity,
        WorthQueryApplicationLiveControls, WorthQueryApplicationProjection,
        WorthQueryAuthenticatedPrincipal, WorthQueryPrincipalResolutionMode,
        WorthQuerySelectedProductOperation,
    },
};
use worth_query_installation::facade::{
    WorthQueryInstalledApplicationCapability, WorthQueryInstalledApplicationQueryBinding,
};

use super::binding::WorthQuerySharedAccessProgram;
use super::denial::{AuthorizationRefusalReason, SharedAccessDenial};
use super::scope_binding::{verify_admitted_scope_entity, BoundScopeIdentity};

use super::watch_delivery::{
    IntentBinding, LiveLease, QueryLiveCause, QueryMarker, QueryParams, QueryPrincipal,
    QueryPrincipalId, QueryResult, QueryScope, QueryTarget,
};

pub(super) type WatchCaps<'a, Schema, Program> = (
    &'a WorthQueryInstalledApplicationCapability<
        Schema,
        <Program as WorthQuerySharedAccessProgram<Schema>>::WatchCapability,
        <Program as WorthQuerySharedAccessProgram<Schema>>::WatchOperation,
        <Program as WorthQuerySharedAccessProgram<Schema>>::WatchCapabilityInput,
    >,
    &'a WorthQueryInstalledApplicationCapability<
        Schema,
        <Program as WorthQuerySharedAccessProgram<Schema>>::ReadCapability,
        <Program as WorthQuerySharedAccessProgram<Schema>>::ReadOperation,
        <Program as WorthQuerySharedAccessProgram<Schema>>::ReadCapabilityInput,
    >,
    <Program as WorthQuerySharedAccessProgram<Schema>>::WatchCapabilityInput,
    <Program as WorthQuerySharedAccessProgram<Schema>>::ReadCapabilityInput,
);

pub(super) fn admit_watch_and_read_caps<Schema, Program>(
    selected: &WorthQuerySelectedProductOperation<'_, Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    caller: (
        &WorthQueryAuthenticatedPrincipal<
            Schema,
            QueryPrincipal<Schema, Program>,
            QueryPrincipalId<Schema, Program>,
        >,
        &WorthQueryRequestScope,
        &BoundScopeIdentity,
    ),
    caps: WatchCaps<'_, Schema, Program>,
) -> Result<
    WorthQueryAdmittedApplicationCapabilityAccess<
        Schema,
        Program::ReadCapability,
        Program::ReadOperation,
        Program::ReadCapabilityInput,
    >,
    SharedAccessDenial,
>
where
    Schema: ApplicationSchema + 'static,
    Program: WorthQuerySharedAccessProgram<Schema>,
    <Program::ReadOperation as ApplicationOperationMarkerIdentity<Schema>>::InputBinding:
        ApplicationStructuredValueBinding<Value = Program::ReadCapabilityInput>,
    <Program::WatchOperation as ApplicationOperationMarkerIdentity<Schema>>::InputBinding:
        ApplicationStructuredValueBinding<Value = Program::WatchCapabilityInput>,
{
    let (principal, request_scope, bound_scope) = caller;
    let (watch_cap, read_cap, watch_input, read_input) = caps;
    let watch_admitted = selected
        .admit_capability_access(phase, principal, watch_cap, watch_input, request_scope)
        .map_err(|_| {
            SharedAccessDenial::AuthorizationRefused(AuthorizationRefusalReason::CapabilityDenied)
        })?;
    verify_admitted_scope_entity(
        &watch_admitted,
        bound_scope,
        AuthorizationRefusalReason::CapabilityDenied,
    )?;
    let read_admitted = selected
        .admit_capability_access(phase, principal, read_cap, read_input, request_scope)
        .map_err(|_| {
            SharedAccessDenial::AuthorizationRefused(AuthorizationRefusalReason::CapabilityDenied)
        })?;
    verify_admitted_scope_entity(
        &read_admitted,
        bound_scope,
        AuthorizationRefusalReason::CapabilityDenied,
    )?;
    Ok(read_admitted)
}

pub(super) fn resolve_principal<Schema, Program>(
    selected: &WorthQuerySelectedProductOperation<'_, Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    args: (
        &WorthQueryInstalledApplicationQueryBinding<Schema, IntentBinding<Schema, Program>>,
        &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        &WorthQueryRequestScope,
    ),
) -> Result<
    WorthQueryAuthenticatedPrincipal<
        Schema,
        QueryPrincipal<Schema, Program>,
        QueryPrincipalId<Schema, Program>,
    >,
    SharedAccessDenial,
>
where
    Schema: ApplicationSchema + 'static,
    Program: WorthQuerySharedAccessProgram<Schema>,
{
    let (binding, external, request_scope) = args;
    selected
        .resolve_authenticated_principal(
            phase,
            binding.principal_binding(),
            external,
            request_scope,
            WorthQueryPrincipalResolutionMode::Ordinary,
        )
        .map_err(|_| {
            SharedAccessDenial::AuthorizationRefused(
                AuthorizationRefusalReason::PrincipalResolutionDenied,
            )
        })
}

pub(super) fn resolve_scope_entity<Schema, Program>(
    selected: &WorthQuerySelectedProductOperation<'_, Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    caller: (
        &WorthQueryAuthenticatedPrincipal<
            Schema,
            QueryPrincipal<Schema, Program>,
            QueryPrincipalId<Schema, Program>,
        >,
        &WorthQueryRequestScope,
    ),
    scope_binding: <IntentBinding<Schema, Program> as ApplicationQueryBinding<Schema>>::ScopeBinding,
) -> Result<
    WorthQueryApplicationEntityIdentity<Schema, QueryScope<Schema, Program>>,
    SharedAccessDenial,
>
where
    Schema: ApplicationSchema + 'static,
    Program: WorthQuerySharedAccessProgram<Schema>,
    <IntentBinding<Schema, Program> as ApplicationQueryBinding<Schema>>::ScopeBinding:
        ApplicationQueryScopeResolution<Schema, QueryPrincipalId<Schema, Program>>,
{
    let (principal, request_scope) = caller;
    let (scope_field, scope_value) = scope_binding.into_field_parts(principal.principal_identity());
    selected
        .resolve_entity(
            phase,
            scope_field,
            scope_value,
            request_scope,
            WorthQueryPrincipalResolutionMode::Ordinary,
        )
        .map_err(|_| {
            SharedAccessDenial::AuthorizationRefused(AuthorizationRefusalReason::ScopeNotFound)
        })
}

pub(super) type OpenLeaseAccess<'a, Schema, Program> = (
    &'a WorthQueryAuthenticatedPrincipal<
        Schema,
        QueryPrincipal<Schema, Program>,
        QueryPrincipalId<Schema, Program>,
    >,
    WorthQueryApplicationEntityIdentity<Schema, QueryScope<Schema, Program>>,
    WorthQueryAdmittedApplicationCapabilityAccess<
        Schema,
        <Program as WorthQuerySharedAccessProgram<Schema>>::ReadCapability,
        <Program as WorthQuerySharedAccessProgram<Schema>>::ReadOperation,
        <Program as WorthQuerySharedAccessProgram<Schema>>::ReadCapabilityInput,
    >,
);

pub(super) type OpenLeasePlan<Schema, Program> = (
    WorthQueryInstalledApplicationQueryBinding<Schema, IntentBinding<Schema, Program>>,
    ApplicationQueryParameterSet<QueryMarker<Schema, Program>>,
    WorthQueryApplicationLiveControls,
);

pub(super) fn open_live_lease_with_disclosure<'home, Schema, Program>(
    selected: WorthQuerySelectedProductOperation<'home, Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    access: OpenLeaseAccess<'_, Schema, Program>,
    plan: OpenLeasePlan<Schema, Program>,
) -> Result<LiveLease<'home, Schema, Program>, SharedAccessDenial>
where
    Schema: ApplicationSchema + 'static,
    Program: WorthQuerySharedAccessProgram<Schema>,
    QueryResult<Schema, Program>:
        WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Program>> + Clone,
{
    let (principal, resolved_scope, disclosure) = access;
    let (binding, parameters, controls) = plan;
    selected
        .open_governed_application_query_live::<
            QueryMarker<Schema, Program>,
            QueryParams<Schema, Program>,
            QueryResult<Schema, Program>,
            QueryPrincipal<Schema, Program>,
            QueryPrincipalId<Schema, Program>,
            QueryScope<Schema, Program>,
            QueryTarget<Schema, Program>,
            QueryLiveCause<Schema, Program>,
            Program::ReadCapability,
            Program::ReadOperation,
            Program::ReadCapabilityInput,
        >(phase, binding.into_query(), principal, resolved_scope, disclosure, parameters, controls)
        .map_err(|_| {
            SharedAccessDenial::AuthorizationRefused(AuthorizationRefusalReason::CapabilityDenied)
        })
}
