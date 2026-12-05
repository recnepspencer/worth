//! Conventional-operation admission phases.

use crate::domain_computation::authorization::admission::operation_observation::OperationScopeObservation;
use std::sync::Arc;
use worth_query_execution_attempt::facade::ports::AuthenticatedPrincipalInternalPort as _;
use worth_query_execution_attempt::facade::ports::{
    AdmittedOperationExecutionPort as _, OperationAdmission,
};
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use worth_query_execution_layout::facade::schema_layout::WorthQueryPrimaryGraphLayout;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;

use worth_query_installation::facade::{
    ApplicationSchema, WorthQueryInstalledApplicationOperation,
};

use super::{WorthQueryAdmittedApplicationOperation, WorthQueryOperationAdmissionIdentity};
use crate::domain_computation::authorization::WorthQueryRetainedAuthorizationDecisionFacts;
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationEntityIdentity, WorthQueryAuthenticatedPrincipal,
    WorthQueryBoundMutationPreconditions, WorthQueryPrimaryGraphApplicationRuntime,
};
use crate::domain_computation::provider_session::{
    WorthQueryGraphWorkAccessContextAffinity, WorthQueryManagedGraphWorkSession,
};
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial;

struct ConventionalAdmissionPreparation<
    'a,
    Schema,
    Principal,
    PrincipalIdentity,
    Operation,
    Input,
    Scope,
> {
    runtime: &'a WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    principal: &'a WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
    scope: &'a WorthQueryApplicationEntityIdentity<Schema, Scope>,
    operation: &'a WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
    request: &'a worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
    preconditions: WorthQueryBoundMutationPreconditions,
    admission_identity: WorthQueryOperationAdmissionIdentity,
    resource_binding_identity: Arc<str>,
    graph_work: WorthQueryManagedGraphWorkSession<WorthQueryPrimaryGraphLayout>,
}

struct ObservedConventionalAdmission<
    'a,
    Schema,
    Principal,
    PrincipalIdentity,
    Operation,
    Input,
    Scope,
> {
    preparation: ConventionalAdmissionPreparation<
        'a,
        Schema,
        Principal,
        PrincipalIdentity,
        Operation,
        Input,
        Scope,
    >,
    authorization: WorthQueryRetainedAuthorizationDecisionFacts,
}

pub fn transition<Schema, Principal, PrincipalIdentity, Operation, Input, Scope>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    bound: crate::domain_computation::authorization::operation_progression::authority_validation::precondition_binding::PreconditionBoundConventionalOperation<
        '_,
        Schema,
        Principal,
        PrincipalIdentity,
        Operation,
        Input,
        Scope,
    >,
) -> Result<
    WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    WorthQueryOperationAuthorizationDenial,
>
where
    Schema: ApplicationSchema,
{
    transition_at(execution, bound, OperationScopeObservation::Current)
}

pub(crate) fn transition_at<Schema, Principal, PrincipalIdentity, Operation, Input, Scope>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    bound: crate::domain_computation::authorization::operation_progression::authority_validation::precondition_binding::PreconditionBoundConventionalOperation<
        '_,
        Schema,
        Principal,
        PrincipalIdentity,
        Operation,
        Input,
        Scope,
    >,
    scope: OperationScopeObservation<'_>,
) -> Result<
    WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    WorthQueryOperationAuthorizationDenial,
>
where
    Schema: ApplicationSchema,
{
    let prepared = prepare_identity_and_graph_work(execution, bound)?;
    let observed = observe_authorization(execution, prepared, scope)?;
    construct_admitted_operation(execution, observed)
}

fn prepare_identity_and_graph_work<
    'bound,
    Schema,
    Principal,
    PrincipalIdentity,
    Operation,
    Input,
    Scope,
>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    bound: crate::domain_computation::authorization::operation_progression::authority_validation::precondition_binding::PreconditionBoundConventionalOperation<
        'bound,
        Schema,
        Principal,
        PrincipalIdentity,
        Operation,
        Input,
        Scope,
    >,
) -> Result<
    ConventionalAdmissionPreparation<
        'bound,
        Schema,
        Principal,
        PrincipalIdentity,
        Operation,
        Input,
        Scope,
    >,
    WorthQueryOperationAuthorizationDenial,
>
where
    Schema: ApplicationSchema,
{
    let crate::domain_computation::authorization::operation_progression::authority_validation::precondition_binding::PreconditionBoundConventionalOperation {
        validated,
        preconditions,
    } = bound;
    let crate::domain_computation::authorization::operation_progression::authority_validation::ValidatedConventionalOperation {
        runtime,
        product,
        principal,
        scope,
        operation,
        request,
    } = validated;
    let admission_identity = WorthQueryOperationAdmissionIdentity::mint().ok_or_else(|| {
        WorthQueryOperationAuthorizationDenial::new(
            WorthQueryOperationAuthorizationDenialKind::Refused(
                AuthorizationRefusal::AdmissionIdentityExhausted,
            ),
            operation.operation(),
        )
    })?;
    let resource_binding_identity = admission_identity.resource_binding_identity();
    let graph_work =
        crate::domain_computation::authorization::graph_work_session::start_operation_graph_work(
            execution,
            runtime,
            product.retained_clone(),
            operation,
            &resource_binding_identity,
            principal.principal_entity_id(),
            WorthQueryGraphWorkAccessContextAffinity::entity(scope.entity_id()),
        )?;
    Ok(ConventionalAdmissionPreparation {
        runtime,
        principal,
        scope,
        operation,
        request,
        preconditions,
        admission_identity,
        resource_binding_identity,
        graph_work: graph_work.with_actor_authentication(principal.retain_authentication()),
    })
}

fn observe_authorization<
    'preparation,
    Schema,
    Principal,
    PrincipalIdentity,
    Operation,
    Input,
    Scope,
>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    mut preparation: ConventionalAdmissionPreparation<
        'preparation,
        Schema,
        Principal,
        PrincipalIdentity,
        Operation,
        Input,
        Scope,
    >,
    scope: OperationScopeObservation<'_>,
) -> Result<
    ObservedConventionalAdmission<
        'preparation,
        Schema,
        Principal,
        PrincipalIdentity,
        Operation,
        Input,
        Scope,
    >,
    WorthQueryOperationAuthorizationDenial,
>
where
    Schema: ApplicationSchema,
{
    let authorization = preparation
        .runtime
        .observe_operation_authorization_with_scope(
            execution,
            preparation.principal,
            preparation.scope,
            preparation.operation,
            &preparation.graph_work,
            scope,
        )?;
    crate::domain_computation::authorization::admission::admit_request(
        preparation.request,
        preparation.operation.operation(),
    )?;
    if preparation.principal.is_expired() {
        return Err(WorthQueryOperationAuthorizationDenial::new(
            WorthQueryOperationAuthorizationDenialKind::Refused(
                AuthorizationRefusal::ExpiredAuthentication,
            ),
            preparation.principal.binding(),
        ));
    }
    preparation
        .graph_work
        .record_decision_facts(authorization.exact_fact_count());
    Ok(ObservedConventionalAdmission {
        preparation,
        authorization,
    })
}

fn construct_admitted_operation<
    Schema: 'static,
    Principal,
    PrincipalIdentity,
    Operation,
    Input,
    Scope,
>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    observed: ObservedConventionalAdmission<
        '_,
        Schema,
        Principal,
        PrincipalIdentity,
        Operation,
        Input,
        Scope,
    >,
) -> Result<
    WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    WorthQueryOperationAuthorizationDenial,
> {
    let ObservedConventionalAdmission {
        preparation,
        authorization,
    } = observed;
    WorthQueryAdmittedApplicationOperation::retain_admission(
        execution,
        preparation.operation,
        OperationAdmission {
            scope: preparation.scope,
            environment_time: preparation
                .runtime
                .environment_time(&preparation.graph_work),
            graph_work: preparation.graph_work,
            authorization,
            registry: &preparation.runtime.authorization,
            preconditions: preparation.preconditions,
            request: preparation.request,
            clock: &preparation.runtime.authorization_clock,
            identity: preparation.admission_identity,
            resource_label: preparation.resource_binding_identity,
            capability_input: None,
        },
    )
}
