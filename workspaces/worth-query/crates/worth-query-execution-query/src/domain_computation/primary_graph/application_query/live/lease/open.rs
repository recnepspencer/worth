use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_runtime::facade::ports::AdvancementPhaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
mod initial_read;
use initial_read::execute_live_initial_read;
use std::marker::PhantomData;

use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityRequest,
    application_query::{ApplicationQueryLiveCauseBinding, ApplicationQueryParameterSet},
    application_schema::ApplicationSchema,
};
use worth_query_installation::facade::WorthQueryInstalledApplicationQuery;

use super::super::admit_live_managed_basis;
use super::super::{
    controls::WorthQueryApplicationLiveControls,
    outcome::{WorthQueryApplicationLiveOpenDenial, WorthQueryApplicationLiveOpenDenialKind},
};
use super::validation::{
    open_admission_denial, open_denial, subscription_capacity_denial, validate_live_binding,
};
use super::WorthQueryApplicationLiveLease;
use crate::domain_computation::primary_graph::{
    application_query::{
        admission::prepare_governed_access,
        disclosure::WorthQueryPendingApplicationQueryGovernance, WorthQueryApplicationProjection,
        WorthQueryApplicationQueryAccessContext, WorthQueryApplicationQueryControls,
    },
    live_delivery::WorthQueryLiveCauseQueue,
    WorthQueryApplicationEntityIdentity, WorthQueryAuthenticatedPrincipal,
    WorthQueryPrimaryGraphApplicationRuntime,
};

struct WorthQueryApplicationLiveOpenRequest<
    'principal,
    Schema,
    Query,
    Parameters,
    QueryResult,
    Principal,
    PrincipalIdentity,
    Scope,
> {
    query: WorthQueryInstalledApplicationQuery<Schema, Query, Parameters, QueryResult, Scope>,
    principal: &'principal WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
    scope: WorthQueryApplicationEntityIdentity<Schema, Scope>,
    parameters: ApplicationQueryParameterSet<Query>,
    controls: WorthQueryApplicationLiveControls,
    product: crate::basis::WorthQueryProductBranchLease,
    application_basis: super::super::super::resource_lifecycle::WorthQueryApplicationBasisLease,
    pending_governance: Option<WorthQueryPendingApplicationQueryGovernance>,
    producer: Option<std::sync::Arc<crate::domain_computation::primary_graph::application_output_demand::OriginalSettledProducerObservation>>,
}

impl<'runtime, Schema>
    crate::domain_computation::primary_graph::WorthQuerySelectedProductOperation<'runtime, Schema>
where
    Schema: ApplicationSchema,
{
    #[allow(clippy::too_many_arguments)]
    pub fn open_application_query_live<
        'principal,
        Query,
        Parameters,
        QueryResult,
        Principal,
        PrincipalIdentity,
        Scope,
        Target,
        Binding,
    >(
        self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        query: WorthQueryInstalledApplicationQuery<Schema, Query, Parameters, QueryResult, Scope>,
        principal: &'principal WorthQueryAuthenticatedPrincipal<
            Schema,
            Principal,
            PrincipalIdentity,
        >,
        scope: WorthQueryApplicationEntityIdentity<Schema, Scope>,
        parameters: ApplicationQueryParameterSet<Query>,
        controls: WorthQueryApplicationLiveControls,
    ) -> Result<
        WorthQueryApplicationLiveLease<
            'runtime,
            Schema,
            Query,
            Parameters,
            QueryResult,
            Principal,
            PrincipalIdentity,
            Scope,
            Target,
            Binding,
        >,
        WorthQueryApplicationLiveOpenDenial,
    >
    where
        QueryResult: WorthQueryApplicationProjection<Schema, Query>,
        Binding: ApplicationQueryLiveCauseBinding<Schema, Query, Scope, Target>,
    {
        let producer = self.original_settled_producer().cloned();
        let (application, product, application_basis) = self.into_parts();
        application.open_application_query_live_with_governance::<
            Query,
            Parameters,
            QueryResult,
            Principal,
            PrincipalIdentity,
            Scope,
            Target,
            Binding,
        >(phase, WorthQueryApplicationLiveOpenRequest {
            query,
            principal,
            scope,
            parameters,
            controls,
            product,
            application_basis,
            pending_governance: None,
            producer,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_governed_application_query_live<
        'principal,
        Query,
        Parameters,
        QueryResult,
        Principal,
        PrincipalIdentity,
        Scope,
        Target,
        Binding,
        Capability,
        Operation,
        Input,
    >(
        self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        query: WorthQueryInstalledApplicationQuery<Schema, Query, Parameters, QueryResult, Scope>,
        principal: &'principal WorthQueryAuthenticatedPrincipal<
            Schema,
            Principal,
            PrincipalIdentity,
        >,
        scope: WorthQueryApplicationEntityIdentity<Schema, Scope>,
        capability: crate::domain_computation::authorization::WorthQueryAdmittedApplicationCapabilityAccess<
            Schema,
            Capability,
            Operation,
            Input,
        >,
        parameters: ApplicationQueryParameterSet<Query>,
        controls: WorthQueryApplicationLiveControls,
    ) -> Result<
        WorthQueryApplicationLiveLease<
            'runtime,
            Schema,
            Query,
            Parameters,
            QueryResult,
            Principal,
            PrincipalIdentity,
            Scope,
            Target,
            Binding,
        >,
        WorthQueryApplicationLiveOpenDenial,
    >
    where
        QueryResult: WorthQueryApplicationProjection<Schema, Query>,
        Binding: ApplicationQueryLiveCauseBinding<Schema, Query, Scope, Target>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope>,
    {
        let producer = self.original_settled_producer().cloned();
        let (application, product, application_basis) = self.into_parts();
        let execution = phase
            .execution_request_for(&application.runtime.product_runtime)
            .map_err(|_| {
                open_denial(
                    WorthQueryApplicationLiveOpenDenialKind::ForeignAdvancementPhase,
                    query.name(),
                )
            })?;
        let access = WorthQueryApplicationQueryAccessContext::new(principal, &scope);
        let query_controls = WorthQueryApplicationQueryControls::<Schema>::product_live(
            product.read_lease(),
            application
                .retain_product_application_basis(&execution, product.observation())
                .map_err(|_| {
                    open_denial(
                        WorthQueryApplicationLiveOpenDenialKind::ProviderVersionUnavailable,
                        query.name(),
                    )
                })?,
            controls.maximum_materialized_record_count(),
            controls.request(),
        )
        .with_original_settled_producer(producer.clone());
        let pending = prepare_governed_access(
            application,
            &query,
            &access,
            capability,
            query_controls.request_scope(),
        )
        .map_err(open_admission_denial)?;
        drop(query_controls);
        application.open_application_query_live_with_governance::<
            Query,
            Parameters,
            QueryResult,
            Principal,
            PrincipalIdentity,
            Scope,
            Target,
            Binding,
        >(phase, WorthQueryApplicationLiveOpenRequest {
            query,
            principal,
            scope,
            parameters,
            controls,
            product,
            application_basis,
            pending_governance: Some(pending),
            producer,
        })
    }
}

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    #[allow(clippy::too_many_arguments)]
    fn open_application_query_live_with_governance<
        'runtime,
        'principal,
        Query,
        Parameters,
        QueryResult,
        Principal,
        PrincipalIdentity,
        Scope,
        Target,
        Binding,
    >(
        &'runtime self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        request: WorthQueryApplicationLiveOpenRequest<
            'principal,
            Schema,
            Query,
            Parameters,
            QueryResult,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
    ) -> Result<
        WorthQueryApplicationLiveLease<
            'runtime,
            Schema,
            Query,
            Parameters,
            QueryResult,
            Principal,
            PrincipalIdentity,
            Scope,
            Target,
            Binding,
        >,
        WorthQueryApplicationLiveOpenDenial,
    >
    where
        QueryResult: WorthQueryApplicationProjection<Schema, Query>,
        Binding: ApplicationQueryLiveCauseBinding<Schema, Query, Scope, Target>,
    {
        let execution = phase
            .execution_request_for(&self.runtime.product_runtime)
            .map_err(|_| {
                open_denial(
                    WorthQueryApplicationLiveOpenDenialKind::ForeignAdvancementPhase,
                    request.query.name(),
                )
            })?;
        validate_live_binding::<Schema, Query, Parameters, QueryResult, Scope, Target, Binding>(
            &request.query,
        )?;
        let retained_product = request.product.retained_clone();
        let access =
            WorthQueryApplicationQueryAccessContext::new(request.principal, &request.scope);
        let query_controls = WorthQueryApplicationQueryControls::product_live(
            request.product.read_lease(),
            request.application_basis,
            request.controls.maximum_materialized_record_count(),
            request.controls.request(),
        )
        .with_original_settled_producer(request.producer);
        let (admitted_parameters, query_controls) = self
            .prepare_application_query_admission(
                &request.query,
                &access,
                request.parameters.clone(),
                query_controls,
            )
            .map_err(open_admission_denial)?;
        let plan = self
            .finish_application_query_admission(
                &execution,
                &request.query,
                &access,
                admitted_parameters,
                query_controls,
                request.pending_governance,
            )
            .map_err(open_admission_denial)?;
        let initial_read = execute_live_initial_read(&execution, self, plan, request.query.name())?;
        let basis = admit_live_managed_basis(
            self,
            request.controls.buffer_capacity(),
            &initial_read.graph_work,
            request.query.name(),
            execution,
        )?;
        let buffer_capacity = request.controls.buffer_capacity();
        let delivery = request.controls.delivery_options();
        let selected_scope = initial_read.scope_identity.clone();
        let selection = (delivery.coalescing == worth_runtime_bridge::facade::DeliveryCoalescing::KeepLatest)
            .then(|| worth_query_execution_attempt::facade::primary_graph::live_delivery::PublicationSelection::cause::<Binding>(selected_scope.clone(), move |batch| {
                batch.contains_effect(Binding::effect(), |payload| {
                    <Binding::ScopeIdentityBinding as worth_query_declaration::facade::application_schema::ApplicationScalarValueBinding>::encode(&Binding::scope_identity(payload))
                        .is_ok_and(|identity| identity == selected_scope)
                })
            }));
        let queue = WorthQueryLiveCauseQueue::open(
            self.runtime.primary_provider.live_delivery_ref(),
            self.runtime.bridge.ordinary(),
            retained_product.observation(),
            buffer_capacity,
            delivery,
            request.controls.wake().cloned(),
            selection,
        )
        .map_err(|_| subscription_capacity_denial(request.query.name()))?;
        Ok(WorthQueryApplicationLiveLease {
            termination_failed: false,
            runtime: self,
            query: request.query,
            scope: request.scope,
            parameters: request.parameters,
            controls: request.controls,
            _opening_product: retained_product,
            governance: initial_read.governance,
            scope_identity: initial_read.scope_identity,
            basis: Some(basis),
            graph_work: Some(initial_read.graph_work),
            read_proof: Some(initial_read.read_proof),
            initial_read_work: Some(initial_read.initial_read_work),
            basis_release: Some(initial_read.basis_release),
            read_completion: None,
            queue,
            _target: PhantomData,
            _thread_affinity: PhantomData,
        })
    }
}
