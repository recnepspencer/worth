//! Capability-access progression into installed operation authority.

use worth_query_execution_layout::facade::schema_layout::WorthQueryPrimaryGraphLayout;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_execution_attempt::facade::ports::{AdmittedOperationExecutionPort as _, OperationAdmission};
use crate::domain_computation::authorization::operation_admission::capability_admission::preparation::observation::admitted_access::AdmittedCapabilityAccessRuntimeExt as _;
use crate::domain_computation::authorization::graph_work_session::start_capability_operation_graph_work;
use crate::domain_computation::authorization::operation_progression::WorthQueryCapabilityOperationProgression;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use crate::domain_computation::authorization::{WorthQueryAdmittedApplicationCapabilityAccess, WorthQueryAdmittedApplicationOperation};
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial;
use crate::domain_computation::primary_graph::{
    WorthQueryBoundMutationPreconditions, WorthQueryPrimaryGraphApplicationRuntime,
};
use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityRequest,
    application_schema::{ApplicationOperationMarkerIdentity, TypedMutationPreconditions},
};
use worth_query_installation::facade::{
    ApplicationSchema, WorthQueryInstalledApplicationOperation,
};

mod authority_validation;
mod borrowed_capability;
mod precondition_binding;
mod projection_equivalence;

use super::super::super::super::super::WorthQueryAdmittedApplicationOperation as OwnerAdmittedOperation;
use authority_validation::{
    validate_operation_graph_work_authority, validate_progression_authority,
};
use precondition_binding::bind_progression_preconditions;
use projection_equivalence::same_projection;

struct RevalidatedOperationAuthority {
    authorization:
        crate::domain_computation::authorization::WorthQueryRetainedAuthorizationDecisionFacts,
    graph_work: crate::domain_computation::provider_session::WorthQueryManagedGraphWorkSession<
        WorthQueryPrimaryGraphLayout,
    >,
}

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    pub fn authorize_capability_operation<Capability, Operation, Input>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        access: WorthQueryAdmittedApplicationCapabilityAccess<Schema, Capability, Operation, Input>,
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
        Operation: ApplicationOperationMarkerIdentity<Schema>,
        Input: ApplicationCapabilityRequest<Schema, Capability>,
    {
        let phase_request = match execution_request_for(phase, &self.product_runtime) {
            Ok(request) => request,
            Err(_) => return Err(worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial::new(worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Refused(AuthorizationRefusal::ForeignPhase), "phase-custody")),
        };
        let execution = &phase_request;
        self.authorize_capability_operation_with_request(
            execution,
            access,
            operation,
            preconditions,
        )
    }

    pub fn authorize_capability_operation_with_request<Capability, Operation, Input>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        access: WorthQueryAdmittedApplicationCapabilityAccess<Schema, Capability, Operation, Input>,
        operation: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
        preconditions: impl std::borrow::Borrow<
            TypedMutationPreconditions<
                Schema,
                Operation,
                <Input as ApplicationCapabilityRequest<Schema, Capability>>::Scope,
            >,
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
        Operation: ApplicationOperationMarkerIdentity<Schema>,
        Input: ApplicationCapabilityRequest<Schema, Capability>,
    {
        crate::domain_computation::authorization::operation_progression::progress_capability_operation(execution,
            self,
            access,
            operation,
            preconditions,
            WorthQueryCapabilityOperationProgression::Ordinary,
        )
    }
}

pub fn validate_capability_operation_authority<Schema, Capability, Operation, Input>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    access: &WorthQueryAdmittedApplicationCapabilityAccess<Schema, Capability, Operation, Input>,
    operation: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
    progression: WorthQueryCapabilityOperationProgression,
) -> Result<(), WorthQueryOperationAuthorizationDenial>
where
    Schema: ApplicationSchema,
    Operation: ApplicationOperationMarkerIdentity<Schema>,
    Input: ApplicationCapabilityRequest<Schema, Capability>,
{
    validate_progression_authority(runtime, access, operation, progression)?;
    validate_current_projection(access)
}

pub fn bind_capability_operation_preconditions<Schema, Capability, Operation, Input>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    access: &WorthQueryAdmittedApplicationCapabilityAccess<Schema, Capability, Operation, Input>,
    operation: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
    preconditions: impl std::borrow::Borrow<
        TypedMutationPreconditions<
            Schema,
            Operation,
            <Input as ApplicationCapabilityRequest<Schema, Capability>>::Scope,
        >,
    >,
) -> Result<WorthQueryBoundMutationPreconditions, WorthQueryOperationAuthorizationDenial>
where
    Schema: ApplicationSchema,
    Input: ApplicationCapabilityRequest<Schema, Capability>,
{
    bind_progression_preconditions(runtime, access, operation, preconditions)
}

pub fn transition_capability_operation<Schema, Capability, Operation, Input>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    access: WorthQueryAdmittedApplicationCapabilityAccess<Schema, Capability, Operation, Input>,
    operation: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
    preconditions: WorthQueryBoundMutationPreconditions,
) -> Result<
    OwnerAdmittedOperation<
        Schema,
        Operation,
        Input,
        <Input as ApplicationCapabilityRequest<Schema, Capability>>::Scope,
    >,
    WorthQueryOperationAuthorizationDenial,
>
where
    Schema: ApplicationSchema,
    Input: ApplicationCapabilityRequest<Schema, Capability>,
{
    let resource_binding_identity = access
        .operation_admission_identity
        .resource_binding_identity();
    let resource_entity_id = access.resource_entity_id();
    let authentication = access.authentication.clone();
    let product = access.read_product(runtime).ok_or_else(|| {
        denial(
            WorthQueryOperationAuthorizationDenialKind::Refused(
                AuthorizationRefusal::GraphWorkAdmissionUnavailable,
            ),
            operation.operation(),
        )
    })?;
    // Re-admission names the current occurrence; its program source must be
    // bound by the selected-product owner before the mutation lease retains it.
    let selected = runtime.on_product(execution, product).map_err(|cause| {
        WorthQueryOperationAuthorizationDenial::product_selection_rejected(
            operation.operation(),
            cause,
        )
    })?;
    let product = selected.product().retained_clone();
    let principal = access.principal_entity_id;
    let installed_capability = access.authorization.installed_capability_identity();
    let super::WorthQueryAdmittedApplicationCapabilityAccess {
        input,
        resolved,
        request_scope,
        governed_input_identity,
        canonical_work,
        authorization,
        operation_admission_identity,
        ..
    } = access;
    let graph_work = start_capability_operation_graph_work(
        execution,
        runtime,
        operation,
        &resource_binding_identity,
        resource_entity_id,
        principal,
        installed_capability,
        product,
    )?;
    validate_operation_graph_work_authority(&graph_work, operation)?;
    let revalidated = revalidate_operation_authorization(
        execution,
        runtime,
        authorization,
        graph_work,
        operation.operation(),
    )?;
    OwnerAdmittedOperation::retain_admission(
        execution,
        operation,
        OperationAdmission {
            scope: resolved.resource(),
            environment_time: runtime.environment_time(&revalidated.graph_work),
            graph_work: revalidated
                .graph_work
                .with_actor_authentication(authentication),
            authorization: revalidated.authorization,
            registry: &runtime.authorization,
            preconditions,
            request: &request_scope,
            clock: &runtime.authorization_clock,
            identity: operation_admission_identity,
            resource_label: resource_binding_identity,
            capability_input: Some((input, governed_input_identity, canonical_work)),
        },
    )
}

fn revalidate_operation_authorization<Schema>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    mut authorization: crate::domain_computation::authorization::WorthQueryRetainedCapabilityAuthorization,
    mut graph_work: crate::domain_computation::provider_session::WorthQueryManagedGraphWorkSession<
        WorthQueryPrimaryGraphLayout,
    >,
    subject: &str,
) -> Result<RevalidatedOperationAuthority, WorthQueryOperationAuthorizationDenial>
where
    Schema: ApplicationSchema,
{
    runtime.refresh_capability_authorization_for_graph_work(
        execution,
        &mut authorization,
        &graph_work,
    )?;
    graph_work.set_retained_decision_facts(authorization.exact_fact_count());
    let session = graph_work.identity();
    let authorization =
        crate::domain_computation::authorization::WorthQueryRetainedAuthorizationDecisionFacts::capability(
            authorization,
        );
    if !authorization.belongs_to_session(session) {
        return Err(WorthQueryOperationAuthorizationDenial::new(
            WorthQueryOperationAuthorizationDenialKind::Refused(
                AuthorizationRefusal::InconsistentDecision,
            ),
            subject,
        ));
    }
    Ok(RevalidatedOperationAuthority {
        authorization,
        graph_work,
    })
}

fn validate_current_projection<Schema, Capability, Operation, Input>(
    access: &WorthQueryAdmittedApplicationCapabilityAccess<Schema, Capability, Operation, Input>,
) -> Result<(), WorthQueryOperationAuthorizationDenial>
where
    Input: ApplicationCapabilityRequest<Schema, Capability>,
{
    let current = access.input.capability_request().map_err(|rejection| {
        denial(
            WorthQueryOperationAuthorizationDenialKind::Refused(
                AuthorizationRefusal::CapabilityProjectionRejected,
            ),
            rejection.subject(),
        )
    })?;
    if same_projection(&access.projection, &current) {
        Ok(())
    } else {
        Err(denial(
            WorthQueryOperationAuthorizationDenialKind::Refused(
                AuthorizationRefusal::CapabilityProjectionRejected,
            ),
            access.operation.as_ref(),
        ))
    }
}

fn denial(
    kind: WorthQueryOperationAuthorizationDenialKind,
    subject: impl Into<String>,
) -> WorthQueryOperationAuthorizationDenial {
    WorthQueryOperationAuthorizationDenial::new(kind, subject)
}
