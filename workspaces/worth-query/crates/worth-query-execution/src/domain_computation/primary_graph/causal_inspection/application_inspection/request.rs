//! A fresh ordinary request retains the original funding through every outcome.
use crate::domain_computation::authorization::{
    application_disclosure::prepare_funded_pending_disclosure,
    WorthQueryAdmittedApplicationCapabilityAccess,
};
use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityRequest,
    application_query::ApplicationQueryScopeBinding,
};

mod action;
mod funding;
mod source;
pub use source::{
    WorthQueryMaterializedSourceInspectionRequest, WorthQueryPerformedSourceInspectionRequest,
    WorthQuerySourceInspectionRequest, WorthQuerySourceReferenceOnlyInspectionRequest,
};
mod connected;
pub use connected::{
    WorthQueryConnectedInspectionRequest, WorthQueryConnectedReferenceOnlyInspectionRequest,
    WorthQueryEvaluatedInspectionRequest, WorthQueryEvaluatedReferenceOnlyInspectionRequest,
    WorthQueryMaterializedConnectedInspectionRequest,
};
mod changed;
pub(in crate::domain_computation::primary_graph::causal_inspection::application_inspection)
use changed::ComparisonSource;
pub use changed::{
    WorthQueryChangedInspectionRequest, WorthQueryChangedReferenceOnlyInspectionRequest,
};
pub(crate) mod binding;
mod rich;
use super::super::WorthQueryApplicationQueryObservation;
use super::{
    stop::{InspectionCause, WorthQueryApplicationInspectionDenial},
    WorthQueryObservedApplicationInspection,
};
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
pub use rich::WorthQueryMaterializedInspectionRequest;
use std::marker::PhantomData;
use worth_execution::{ExecutionAllocationPolicy, ExecutionMemoryReservation, ExecutionRequest};
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::application_query::ApplicationQueryBinding;
use worth_query_installation::facade::ApplicationSchema;

type PendingInspectionPolicy<'a, Schema, Binding> = dyn FnMut(
        &ExecutionRequest<'_, '_>,
        &worth_query_installation::facade::WorthQueryInstalledApplicationQueryBinding<Schema, Binding>,
        worth_relational::facade::identity::EntityId,
        worth_relational::facade::identity::EntityId,
        &mut Option<ExecutionMemoryReservation>,
    ) -> Result<
        (
            Option<crate::domain_computation::authorization::application_disclosure::WorthQueryPendingApplicationQueryGovernance>,
            Option<crate::domain_computation::authorization::application_disclosure::WorthQueryPendingApplicationQueryGovernance>,
        ),
        InspectionCause,
    > + 'a;

/// Borrowed original observation and fresh request; construction reads no graph.
pub struct InspectionOrigin<'a, 'p, 'r, Schema, Original, Binding> {
    runtime: &'a WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    external: &'p WorthQueryAuthenticatedExternalPrincipal<Schema>,
    request: &'r WorthQueryRequestScope,
    original: Original,
    allocation_policy: ExecutionAllocationPolicy<'a, 'a>,
    binding: PhantomData<fn() -> Binding>,
}

pub type WorthQueryApplicationInspectionRequest<'a, 'p, 'r, 'o, Schema, Binding> =
    InspectionOrigin<'a, 'p, 'r, Schema, &'o WorthQueryApplicationQueryObservation, Binding>;

/// Carries the original request and its selected disclosure posture. Only this
/// module's transitions can advance the posture, and rich selection owns its policy.
pub struct InspectionSelection<Request, Posture>(Request, Posture);

impl<Request, Posture: Default> InspectionSelection<Request, Posture> {
    fn select(request: Request) -> Self {
        Self(request, Posture::default())
    }
}

#[derive(Default)]
pub struct Explanation;
#[derive(Default)]
pub struct ReferenceOnly;
#[derive(Default)]
pub struct Evaluated;
#[derive(Default)]
pub struct EvaluatedReferenceOnly;
#[derive(Default)]
pub struct MaterializedConnection;

/// Selects the meaning established by one genuine completed original query.
pub type WorthQueryObservedInspectionRequest<'a, 'p, 'r, 'o, Schema, Binding> = InspectionSelection<
    WorthQueryApplicationInspectionRequest<'a, 'p, 'r, 'o, Schema, Binding>,
    Explanation,
>;

/// Admits the Query reference and fixed metadata without lower-family claims.
pub type WorthQueryReferenceOnlyInspectionRequest<'a, 'p, 'r, 'o, Schema, Binding> =
    InspectionSelection<
        WorthQueryApplicationInspectionRequest<'a, 'p, 'r, 'o, Schema, Binding>,
        ReferenceOnly,
    >;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Inspects the current occurrence of the original branch, with fresh access.
    pub fn inspect_application_observation<'a, 'p, 'r, 'o, Binding>(
        &'a self,
        external: &'p WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &'r WorthQueryRequestScope,
        original: &'o WorthQueryApplicationQueryObservation,
    ) -> WorthQueryApplicationInspectionRequest<'a, 'p, 'r, 'o, Schema, Binding>
    where
        Binding: ApplicationQueryBinding<Schema>,
    {
        InspectionOrigin {
            runtime: self,
            external,
            request,
            original,
            allocation_policy: ExecutionAllocationPolicy::SystemAllocation,
            binding: PhantomData,
        }
    }
}

impl<'a, 'p, 'r, 'o, Schema, Binding>
    WorthQueryApplicationInspectionRequest<'a, 'p, 'r, 'o, Schema, Binding>
{
    pub fn why_observed(
        self,
    ) -> WorthQueryObservedInspectionRequest<'a, 'p, 'r, 'o, Schema, Binding> {
        InspectionSelection::<_, Explanation>::select(self)
    }
}

impl<'a, 'p, 'r, 'o, Schema, Binding>
    WorthQueryObservedInspectionRequest<'a, 'p, 'r, 'o, Schema, Binding>
{
    pub fn reference_only(
        self,
    ) -> WorthQueryReferenceOnlyInspectionRequest<'a, 'p, 'r, 'o, Schema, Binding> {
        InspectionSelection::<_, ReferenceOnly>::select(self.0)
    }
}

impl<'a, 'p, 'r, 'o, Schema, Binding>
    WorthQueryReferenceOnlyInspectionRequest<'a, 'p, 'r, 'o, Schema, Binding>
where
    Schema: ApplicationSchema,
    Binding: ApplicationQueryBinding<Schema>,
{
    /// Funds the same fresh request under a real caller lease. The default
    /// SystemAllocation delegates to the installed World's execution policy.
    pub fn with_allocation_policy<'funding>(
        self,
        allocation_policy: ExecutionAllocationPolicy<'funding, 'funding>,
    ) -> WorthQueryReferenceOnlyInspectionRequest<'funding, 'p, 'r, 'o, Schema, Binding>
    where
        'a: 'funding,
    {
        InspectionSelection::<_, ReferenceOnly>::select(
            self.0.with_allocation_policy_core(allocation_policy),
        )
    }

    pub fn execute(
        self,
    ) -> Result<WorthQueryObservedApplicationInspection<'o>, WorthQueryApplicationInspectionDenial>
    {
        self.0.execute_with(|_, _, _, _, _| Ok(None))
    }
}

impl<'a, 'p, 'r, Schema, Original, Binding>
    InspectionOrigin<'a, 'p, 'r, Schema, Original, Binding>
{
    fn with_allocation_policy_core<'funding>(
        self,
        allocation_policy: ExecutionAllocationPolicy<'funding, 'funding>,
    ) -> InspectionOrigin<'funding, 'p, 'r, Schema, Original, Binding>
    where
        'a: 'funding,
    {
        InspectionOrigin {
            runtime: self.runtime,
            external: self.external,
            request: self.request,
            original: self.original,
            allocation_policy,
            binding: PhantomData,
        }
    }
}

impl<'o, Schema: ApplicationSchema, Binding: ApplicationQueryBinding<Schema>>
    WorthQueryApplicationInspectionRequest<'_, '_, '_, 'o, Schema, Binding>
{
    fn open<T>(
        &self,
        body: impl FnOnce(&ExecutionRequest<'_, '_>) -> Result<T, InspectionCause>,
    ) -> Result<T, InspectionCause> {
        funding::open(self.runtime, self.request, self.allocation_policy, body)
    }
}

impl<'o, Schema, Binding> WorthQueryReferenceOnlyInspectionRequest<'_, '_, '_, 'o, Schema, Binding>
where
    Schema: ApplicationSchema,
    Binding: ApplicationQueryBinding<Schema>,
{
    pub fn execute_governed<Capability, Operation, Input>(
        self,
        capability: WorthQueryAdmittedApplicationCapabilityAccess<
            Schema,
            Capability,
            Operation,
            Input,
        >,
    ) -> Result<WorthQueryObservedApplicationInspection<'o>, WorthQueryApplicationInspectionDenial>
    where
        Input: ApplicationCapabilityRequest<
            Schema,
            Capability,
            Scope = <Binding::ScopeBinding as ApplicationQueryScopeBinding<Schema>>::Scope,
        >,
    {
        let runtime = self.0.runtime;
        let request = self.0.request;
        self.0
            .execute_with(|execution, installed, principal, scope, memory| {
                prepare_capability(
                    runtime, request, execution, installed, principal, scope, capability, memory,
                )
                .map(Some)
            })
    }
}

#[allow(clippy::too_many_arguments)]
fn prepare_capability<Schema, Binding, Capability, Operation, Input>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    request: &WorthQueryRequestScope,
    execution: &ExecutionRequest<'_, '_>,
    installed: &worth_query_installation::facade::WorthQueryInstalledApplicationQueryBinding<Schema, Binding>,
    principal: worth_relational::facade::identity::EntityId,
    scope: worth_relational::facade::identity::EntityId,
    capability: WorthQueryAdmittedApplicationCapabilityAccess<Schema, Capability, Operation, Input>,
    memory: &mut Option<ExecutionMemoryReservation>,
) -> Result<crate::domain_computation::authorization::application_disclosure::WorthQueryPendingApplicationQueryGovernance, InspectionCause>
where
    Schema: ApplicationSchema,
    Binding: ApplicationQueryBinding<Schema>,
    Input: ApplicationCapabilityRequest<Schema, Capability,
        Scope = <Binding::ScopeBinding as ApplicationQueryScopeBinding<Schema>>::Scope>,
{
    prepare_funded_pending_disclosure(
        runtime.inner(),
        installed.query().binding_identity(),
        principal,
        scope,
        capability,
        |original| {
            original.interruption().map_or(Ok(()), |cause| {
                Err(InspectionCause::Admission(
                    super::admission::InspectionAdmissionDenial::RequestControl(cause),
                ))
            })
        },
        || {
            super::admission::require_request(execution, request)
                .map_err(InspectionCause::Admission)
        },
        || {
            InspectionCause::Admission(
                super::admission::InspectionAdmissionDenial::ForeignIssuedAccess,
            )
        },
        |denial| {
            InspectionCause::Admission(
                super::admission::InspectionAdmissionDenial::Capability(denial),
            )
        },
        || {
            InspectionCause::Admission(
                super::admission::InspectionAdmissionDenial::Governance(
                    crate::domain_computation::authorization::application_disclosure::WorthQueryApplicationQueryGovernanceDenialKind::CapabilityMismatch,
                ),
            )
        },
        execution,
        memory,
        |cause| {
            InspectionCause::Admission(super::admission::InspectionAdmissionDenial::Storage(
                cause,
            ))
        },
    )
}
