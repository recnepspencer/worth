//! Public conventional mutation authority on one issued selected Product.

use crate::domain_computation::primary_graph::product_operation::WorthQuerySelectedProductOperation;
use std::sync::Arc;
use worth_query_execution_attempt::facade::ports::AuthenticatedPrincipalInternalPort as _;
use worth_query_execution_attempt::facade::ports::{
    AdmittedOperationExecutionPort as _, OperationAdmission,
};
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductObservationLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;

use worth_query_admission::facade::authenticated_principal::WorthQueryRequestInterruption;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_admission::integration::WorthQueryPreparedApplicationOperationGraphWork;
use worth_query_declaration::facade::application_operation::ApplicationMutationBinding;
use worth_query_declaration::facade::application_operation::ApplicationMutationScopeBinding;
use worth_query_declaration::facade::application_schema::ApplicationEntityMarkerIdentity;
use worth_query_declaration::facade::application_schema::TypedMutationPreconditions;
use worth_query_installation::facade::ApplicationSchema;
use worth_query_installation::facade::WorthQueryCurrentRetainedMutationBinding;
use worth_query_installation::facade::WorthQueryInstalledApplicationOperationAuthorization;

use super::identity_admitted::mint_operation_identity_admitted;
use super::identity_admitted::AdmittedOperationIdentityStop;
use super::WorthQueryAdmittedApplicationOperation;
use crate::domain_computation::authorization::admission::operation_observation::OperationScopeObservation;
use crate::domain_computation::authorization::admission::validate_static_authority_retained;
use crate::domain_computation::authorization::admission::WorthQueryRetainedMutationStaticStop;
use crate::domain_computation::authorization::start_selected_operation_graph_work_admitted;
use crate::domain_computation::authorization::SelectedOperationGraphWorkStop;
use crate::domain_computation::primary_graph::bind_empty_mutation_preconditions_admitted;
use crate::domain_computation::primary_graph::shared_request_basis::SharedSelectedProductOperation;
use crate::domain_computation::primary_graph::EmptyMutationPreconditionAdmissionStop;
use crate::domain_computation::primary_graph::WorthQueryIssuedSelectedPrincipal;
use crate::domain_computation::primary_graph::WorthQueryIssuedSelectedScope;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::provider_session::WorthQueryGraphWorkAccessContextAffinity;

#[path = "selected_conventional/applied_source.rs"]
mod applied_source;
pub use applied_source::authorize_applied_control_mutation_on_selected;
use applied_source::SelectedMutationScope;
#[path = "selected_conventional/ordinary.rs"]
mod ordinary;
pub use ordinary::authorize_public_mutation_on_selected;

pub enum SelectedConventionalAdmissionStop {
    ForeignIssuedSource,
    UnsupportedAuthorization,
    Interrupted(WorthQueryRequestInterruption),
    ExpiredAuthentication,
    Authorization(worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial),
    Preconditions(EmptyMutationPreconditionAdmissionStop),
    IdentityExhausted,
    GraphWork(SelectedOperationGraphWorkStop),
    Principal,

    AccountingOverflow,
}

#[allow(clippy::too_many_arguments)]
fn authorize_mutation_products<Schema, Binding, Scope>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    shared: &SharedSelectedProductOperation<WorthQuerySelectedProductOperation<'_, Schema>>,
    current: &WorthQueryCurrentRetainedMutationBinding<'_, Schema, Binding>,
    prepared: &WorthQueryPreparedApplicationOperationGraphWork,
    principal: &WorthQueryIssuedSelectedPrincipal<
        '_,
        '_,
        Schema,
        Binding::Principal,
        Binding::PrincipalIdentity,
    >,
    scope: SelectedMutationScope<'_, '_, '_, Schema, Scope>,
    request: &WorthQueryRequestScope,
) -> Result<
    WorthQueryAdmittedApplicationOperation<Schema, Binding::Operation, Binding::Input, Scope>,
    SelectedConventionalAdmissionStop,
>
where
    Schema: ApplicationSchema,
    Binding: ApplicationMutationBinding<Schema>,
    Scope: ApplicationEntityMarkerIdentity<Schema>,
    Binding::ScopeBinding: ApplicationMutationScopeBinding<Schema, Scope = Scope>,
{
    use SelectedConventionalAdmissionStop as Stop;

    if !std::ptr::eq(principal.selected(), shared.selected())
        || !scope.admits_selection(shared.selected(), request)
        || !principal.request().same_request(request)
    {
        return Err(Stop::ForeignIssuedSource);
    }
    // Preserve the request-first refusal before static authority, identity
    // minting, or capacity and session preparation.

    if let Some(interruption) = request.interruption() {
        return Err(Stop::Interrupted(interruption));
    }
    let operation = current.operation();
    crate::domain_computation::authorization::admission::validate_admission_clock(
        runtime.authorization_clock.admission_clock(),
        principal.principal().clock(),
        request,
        operation.operation(),
    )
    .map_err(SelectedConventionalAdmissionStop::Authorization)?;
    validate_static_authority_retained(runtime, principal.principal(), scope.scope(), current)
        .map_err(|stop| match stop {
            WorthQueryRetainedMutationStaticStop::Authorization(denial) => {
                Stop::Authorization(denial)
            }
        })?;
    let supported = match operation.contracts().authorization() {
        WorthQueryInstalledApplicationOperationAuthorization::Abilities => {
            !operation.contracts().ability_requirements().is_empty()
        }
        WorthQueryInstalledApplicationOperationAuthorization::Principal => {
            operation.contracts().ability_requirements().is_empty()
        }
        WorthQueryInstalledApplicationOperationAuthorization::Capability => false,
    };
    if !supported {
        return Err(Stop::UnsupportedAuthorization);
    }

    let preconditions = bind_empty_mutation_preconditions_admitted(TypedMutationPreconditions::<
        Schema,
        Binding::Operation,
        Scope,
    >::default())
    .map_err(Stop::Preconditions)?;
    let (admission_identity, resource_binding_identity) = mint_operation_identity_admitted()
        .map_err(|stop| match stop {
            AdmittedOperationIdentityStop::Exhausted => Stop::IdentityExhausted,
            AdmittedOperationIdentityStop::AccountingOverflow => Stop::AccountingOverflow,
        })?;
    // These getter arguments and the access-context scalar are formed by
    // this caller before the selected graph-session owner begins preflight.

    let mut graph_work = start_selected_operation_graph_work_admitted(
        runtime,
        shared,
        None,
        current,
        prepared,
        &resource_binding_identity,
        principal.principal().principal_entity_id(),
        WorthQueryGraphWorkAccessContextAffinity::entity(scope.scope().entity_id()),
        request,
    )
    .map_err(Stop::GraphWork)?;

    let scope_observation = match &scope {
        SelectedMutationScope::Issued(_) => OperationScopeObservation::Current,
        SelectedMutationScope::Applied {
            before, candidate, ..
        } => OperationScopeObservation::Applied {
            before,
            candidate,
            resolve_reading: None,
        },
    };
    let authorization = runtime
        .observe_operation_authorization_with_scope(
            execution,
            principal.principal(),
            scope.scope(),
            operation,
            &graph_work,
            scope_observation,
        )
        .map_err(Stop::Authorization)?;

    if let Some(interruption) = request.interruption() {
        return Err(Stop::Interrupted(interruption));
    }
    if principal.principal().is_expired() {
        return Err(Stop::ExpiredAuthentication);
    }
    graph_work.record_decision_facts(authorization.exact_fact_count());

    let admitted = WorthQueryAdmittedApplicationOperation::retain_admission(
        execution,
        operation,
        OperationAdmission {
            scope: scope.scope(),
            environment_time: runtime.environment_time(&graph_work),
            graph_work: graph_work
                .with_actor_authentication(principal.principal().retain_authentication()),
            authorization,
            registry: &runtime.authorization,
            preconditions,
            request,
            clock: &runtime.authorization_clock,
            identity: admission_identity,
            resource_label: resource_binding_identity,
            capability_input: None,
        },
    )
    .map_err(Stop::Authorization)?;
    if let Some(interruption) = request.interruption() {
        return Err(Stop::Interrupted(interruption));
    }
    if principal.principal().is_expired() {
        return Err(Stop::ExpiredAuthentication);
    }
    Ok(admitted)
}
