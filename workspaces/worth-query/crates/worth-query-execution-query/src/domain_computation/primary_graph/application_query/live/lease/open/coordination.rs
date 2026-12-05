use super::super::super::admit_live_managed_basis;
use super::super::validation::subscription_capacity_denial;
use super::super::validation::validate_live_binding;
use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::primary_graph::live_delivery::WorthQueryLiveCauseQueue;
use std::marker::PhantomData;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    #[allow(clippy::too_many_arguments)]
    pub(super) fn open_application_query_live_with_governance<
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
        let execution = execution_request_for(phase, &self.product_runtime).map_err(|_| {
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
            self.primary_provider.live_delivery_ref(),
            self.bridge.ordinary(),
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
