//! Static capability admission and graph-work preparation.
use worth_query_execution_layout::facade::schema_layout::WorthQueryPrimaryGraphLayout;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
mod selector_indexes;

use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_declaration::facade::application_capability::{
    ApplicationCapabilityRequest, ApplicationCapabilityRequestProjection,
};
use worth_query_declaration::facade::application_operation::{
    ApplicationCanonicalWork, ApplicationEncodedInput,
};
use worth_query_declaration::facade::application_schema::ApplicationStructuredValueBinding;
use worth_query_installation::facade::{
    ApplicationSchema, WorthQueryInstalledApplicationCapability,
};

use crate::domain_computation::authorization::capability_registry::WorthQueryInstalledCapabilityPlan;
use crate::domain_computation::authorization::{
    WorthQueryOperationAdmissionIdentity, WorthQueryRuntimeTimeSample,
};
use crate::domain_computation::primary_graph::{
    WorthQueryApprovedElevation, WorthQueryAuthenticatedPrincipal,
    WorthQueryPrimaryGraphApplicationRuntime,
};
use crate::domain_computation::provider_session::WorthQueryManagedGraphWorkSession;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial;

pub mod observation;
pub(crate) mod preflight;

pub use observation::WorthQueryAdmittedApplicationCapabilityAccess;
pub use observation::{WorthQueryCapabilityContextKey, WorthQueryResolvedCapabilityRequest};
pub use observation::{
    WorthQueryCurrentCapabilityObservation, WorthQueryDelegationResolvedRequest,
    WorthQueryExactCapabilityObservationContext,
};

/// The input one capability admission governs.
pub enum CapabilityAdmissionInput<InputBinding>
where
    InputBinding: ApplicationStructuredValueBinding,
{
    /// Admission derives the input identity itself and reports that work.
    Derive(InputBinding::Value),
    /// The request already encoded the input; admission reuses its identity
    /// and reports only the work the carrier still has to report.
    Encoded(ApplicationEncodedInput<InputBinding>),
}

impl<InputBinding> CapabilityAdmissionInput<InputBinding>
where
    InputBinding: ApplicationStructuredValueBinding,
{
    fn value(&self) -> &InputBinding::Value {
        match self {
            Self::Derive(input) => input,
            Self::Encoded(encoded) => encoded.input(),
        }
    }
}

pub fn complete_capability_admission<
    'a,
    Schema,
    Principal,
    PrincipalIdentity,
    Capability,
    Operation,
    Input,
>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    prepared: PreparedCapabilityAdmission<
        'a,
        Schema,
        Principal,
        PrincipalIdentity,
        Capability,
        Operation,
        Input,
    >,
) -> Result<
    WorthQueryAdmittedApplicationCapabilityAccess<Schema, Capability, Operation, Input>,
    WorthQueryOperationAuthorizationDenial,
>
where
    Schema: ApplicationSchema,
    Input: ApplicationCapabilityRequest<Schema, Capability>,
{
    let observed = observation::observe_current_capability(execution, prepared)?;
    Ok(observation::admit_observed_capability(observed))
}

pub struct PreparedCapabilityAdmission<
    'a,
    Schema,
    Principal,
    PrincipalIdentity,
    Capability,
    Operation,
    Input,
> where
    Input: ApplicationCapabilityRequest<Schema, Capability>,
{
    runtime: &'a WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    principal: &'a WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
    capability: &'a WorthQueryInstalledApplicationCapability<Schema, Capability, Operation, Input>,
    approved: Option<&'a WorthQueryApprovedElevation>,
    input: worth_query_declaration::facade::application_operation::ApplicationSharedInput<Input>,
    request_scope: WorthQueryRequestScope,
    installed: &'a WorthQueryInstalledCapabilityPlan,
    projection: ApplicationCapabilityRequestProjection<
        Schema,
        <Input as ApplicationCapabilityRequest<Schema, Capability>>::Scope,
        <Input as ApplicationCapabilityRequest<Schema, Capability>>::Context,
    >,
    governed_input_identity: [u8; 32],
    governed_input_work: ApplicationCanonicalWork,
    sample: WorthQueryRuntimeTimeSample,
    operation_admission_identity: WorthQueryOperationAdmissionIdentity,
    graph_work: WorthQueryManagedGraphWorkSession<WorthQueryPrimaryGraphLayout>,
    pub workflow_actor: Option<crate::domain_computation::primary_graph::application_attempt::WorthQueryWorkflowActorContext>,
    _seal: PreparedSeal,
}

struct PreparedSeal;

impl<'a, Schema, Principal, PrincipalIdentity, Capability, Operation, Input>
    PreparedCapabilityAdmission<
        'a,
        Schema,
        Principal,
        PrincipalIdentity,
        Capability,
        Operation,
        Input,
    >
where
    Input: ApplicationCapabilityRequest<Schema, Capability>,
{
    const fn runtime(&self) -> &'a WorthQueryPrimaryGraphApplicationRuntime<Schema> {
        self.runtime
    }

    const fn principal(
        &self,
    ) -> &'a WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity> {
        self.principal
    }

    const fn capability(
        &self,
    ) -> &'a WorthQueryInstalledApplicationCapability<Schema, Capability, Operation, Input> {
        self.capability
    }

    const fn approved(&self) -> Option<&'a WorthQueryApprovedElevation> {
        self.approved
    }

    const fn installed(&self) -> &'a WorthQueryInstalledCapabilityPlan {
        self.installed
    }

    const fn projection(
        &self,
    ) -> &ApplicationCapabilityRequestProjection<
        Schema,
        <Input as ApplicationCapabilityRequest<Schema, Capability>>::Scope,
        <Input as ApplicationCapabilityRequest<Schema, Capability>>::Context,
    > {
        &self.projection
    }

    const fn sample(&self) -> &WorthQueryRuntimeTimeSample {
        &self.sample
    }

    const fn graph_work(&self) -> &WorthQueryManagedGraphWorkSession<WorthQueryPrimaryGraphLayout> {
        &self.graph_work
    }

    fn record_admission_decisions(&mut self) {
        self.graph_work.record_decision_facts(2);
    }
}

pub fn prepare_capability_admission<
    'a,
    Schema,
    Principal,
    PrincipalIdentity,
    Capability,
    Operation,
    Input,
>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &'a WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    product: &crate::basis::WorthQueryProductBranchLease,
    principal: &'a WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
    capability: &'a WorthQueryInstalledApplicationCapability<Schema, Capability, Operation, Input>,
    input: CapabilityAdmissionInput<
        <Operation as worth_query_declaration::facade::application_schema::ApplicationOperationMarkerIdentity<Schema>>::InputBinding,
    >,
    request: &WorthQueryRequestScope,
    approved: Option<&'a WorthQueryApprovedElevation>,
) -> Result<
    PreparedCapabilityAdmission<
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
    Operation:
        worth_query_declaration::facade::application_schema::ApplicationOperationMarkerIdentity<
                Schema,
            > + 'static,
    <Operation as worth_query_declaration::facade::application_schema::ApplicationOperationMarkerIdentity<Schema>>::InputBinding:
        worth_query_declaration::facade::application_schema::ApplicationStructuredValueBinding<
            Value = Input,
        >,
    Input: ApplicationCapabilityRequest<Schema, Capability> + 'static,
{
    preflight::validate_static_authority(runtime, principal, capability)?;
    let installed = preflight::admit_installed_plan(runtime, capability, approved)?;
    let operation = preflight::resolve_installed_operation(runtime, capability)?;
    preflight::validate_input::<Schema, Operation, Input>(input.value(), &operation)?;
    let projection = preflight::project_request(input.value(), installed, capability, approved)?;
    let governed_input =
        preflight::govern_input::<Schema, Capability, Operation, Input>(input, capability)?;
    let governed_input_identity = *governed_input.identity();
    let governed_input_work = governed_input.canonical_work();
    let input = governed_input.into_shared_input();
    let sample = preflight::sample_trusted_time(runtime, capability, installed)?;
    let operation_admission_identity = preflight::mint_operation_admission(capability)?;
    let graph_work = preflight::start_graph_work(
        execution,
        runtime,
        product.retained_clone(),
        principal,
        capability,
        &operation,
    )?;
    Ok(PreparedCapabilityAdmission {
        runtime,
        principal,
        capability,
        approved,
        input,
        request_scope: request.clone(),
        installed,
        projection,
        governed_input_identity,
        governed_input_work,
        sample,
        operation_admission_identity,
        graph_work,
        workflow_actor: None,
        _seal: PreparedSeal,
    })
}

fn denial(
    kind: WorthQueryOperationAuthorizationDenialKind,
    subject: impl Into<String>,
) -> WorthQueryOperationAuthorizationDenial {
    WorthQueryOperationAuthorizationDenial::new(kind, subject)
}
