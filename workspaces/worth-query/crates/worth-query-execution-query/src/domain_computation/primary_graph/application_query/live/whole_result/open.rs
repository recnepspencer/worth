//! Opening a whole-result live subscription: metered commit-aligned subscription
//! open, initial authorized whole-result read, footprint capture, and managed
//! bridge basis admission.
use super::wake_selection::{WakePolicyEvidence, WholeResultWakeSelection};
use std::marker::PhantomData;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_declaration::facade::{
    application_query::ApplicationQueryParameterSet, application_schema::ApplicationSchema,
};
use worth_query_execution_attempt::facade::ports::{
    AuthenticatedPrincipalInternalPort as _, PrimaryGraphProviderInternalPort as _,
};
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_runtime::facade::ports::{
    ProductBranchLeaseInternalPort as _, ProductRuntimeBranchLifecycleInternalPort as _,
};
use worth_query_installation::facade::{
    WorthQueryInstalledApplicationQuery, WorthQueryInstalledApplicationQueryAuthorization,
};

mod selected;

use super::super::admit_live_managed_basis;
use super::super::controls::WorthQueryApplicationLiveControls;
use super::super::lease::validation::{open_admission_denial, open_denial, open_read_denial};
use super::super::outcome::{
    WorthQueryApplicationLiveOpenDenial, WorthQueryApplicationLiveOpenDenialKind,
};
use super::denial::{
    map_open_branch_admission_denial, map_open_footprint_stop, map_open_live_admission_denial,
    map_open_one_shot_denial,
};
use super::recipe::{FootprintEvidence, WakeAuthorization, WholeResultInvalidationRecipe};
use super::{
    WorthQueryApplicationWholeResultLiveLease, WorthQueryApplicationWholeResultLiveSnapshot,
};
use crate::domain_computation::primary_graph::{
    application_query::{
        authorized_read::{execute_authorized_read, refresh_governed_authorization},
        disclosure::WorthQueryPendingApplicationQueryGovernance,
        one_shot::outcome::complete_one_shot,
        read_execution::{persistent_names::observe_persistent_names, read_bounded_root_rows},
        WorthQueryApplicationProjection, WorthQueryApplicationQueryAccessContext,
        WorthQueryApplicationQueryControls,
    },
    WorthQueryApplicationEntityIdentity, WorthQueryAuthenticatedPrincipal,
    WorthQueryPrimaryGraphApplicationRuntime,
};

struct WholeResultLiveOpenRequest<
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
    producer: Option<
        std::sync::Arc<
            crate::domain_computation::primary_graph::application_output_demand::OriginalSettledProducerObservation,
        >,
    >,
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    fn open_whole_result_live_with_governance<
        'runtime,
        'principal,
        Query,
        Parameters,
        QueryResult,
        Principal,
        PrincipalIdentity,
        Scope,
    >(
        &'runtime self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        request: WholeResultLiveOpenRequest<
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
        WorthQueryApplicationWholeResultLiveLease<
            'runtime,
            Schema,
            Query,
            Parameters,
            QueryResult,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
        WorthQueryApplicationLiveOpenDenial,
    >
    where
        QueryResult: WorthQueryApplicationProjection<Schema, Query>,
    {
        let execution = execution_request_for(phase, &self.product_runtime).map_err(|_| {
            open_denial(
                WorthQueryApplicationLiveOpenDenialKind::ForeignAdvancementPhase,
                request.query.name(),
            )
        })?;
        if !request.query.is_live_whole_result() {
            return Err(open_denial(
                WorthQueryApplicationLiveOpenDenialKind::LiveContractMissing,
                request.query.name(),
            ));
        }
        let retained_product = request.product.retained_clone();
        let opening_branch = retained_product.observation().branch_identity().clone();
        let opening_incarnation = retained_product.observation().lifecycle_incarnation();
        use WorthQueryInstalledApplicationQueryAuthorization::{Public, RowAbility};
        let wake_selection = match request.query.authorization() {
            RowAbility(_) => None,
            authorization => WholeResultWakeSelection::open(
                &execution,
                request.controls.observation(),
                matches!(authorization, Public) && request.pending_governance.is_none(),
                retained_product.relational_basis().identity().branch_id(),
            )
            .map_err(|stop| map_open_footprint_stop(stop, request.query.name()))?,
        };
        let selected = retained_product.observation();
        let subscription = self
            .primary_provider
            .live_delivery_ref()
            .subscribe_funded(
                &execution,
                selected,
                request.controls.delivery_options(),
                request.controls.wake().cloned(),
                wake_selection
                    .as_ref()
                    .map(WholeResultWakeSelection::publication_filter),
                self.bridge.ordinary(),
            )
            .map_err(|denial| map_open_live_admission_denial(denial, request.query.name()))?;
        // Confirm the World head after joining. A commit could have published
        // in an unowned partition and retired it before the join.
        let current = self
            .product_runtime
            .admit_product_branch(&opening_branch)
            .map_err(|cause| map_open_branch_admission_denial(cause, request.query.name()))?;
        if current.observation().lifecycle_incarnation() != opening_incarnation
            || current.observation().selected_commit() != selected.selected_commit()
        {
            return Err(open_denial(
                WorthQueryApplicationLiveOpenDenialKind::ProviderVersionUnavailable,
                request.query.name(),
            ));
        }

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
        let mut plan = self
            .finish_application_query_admission(
                &execution,
                &request.query,
                &access,
                admitted_parameters,
                query_controls,
                request.pending_governance,
            )
            .map_err(open_admission_denial)?;
        if let Err(denial) = refresh_governed_authorization(&execution, self, &mut plan) {
            let _ = plan.basis.release();
            return Err(open_read_denial(denial, request.query.name()));
        }

        let (raw, authorization_work, read_proof) =
            match execute_authorized_read(&execution, self, &plan, |runtime, graph, plan| {
                let mut raw = read_bounded_root_rows(runtime, &execution, graph, plan, None)?;
                if QueryResult::NAME_REQUIREMENT.reads_names() {
                    observe_persistent_names(
                        runtime,
                        &execution,
                        plan,
                        &mut raw,
                        QueryResult::NAME_REQUIREMENT.reads_groups(),
                    );
                }
                Ok(raw)
            }) {
                Ok(ok) => ok,
                Err(denial) => {
                    let _ = plan.basis.release();
                    return Err(open_read_denial(denial, request.query.name()));
                }
            };

        let basis = admit_live_managed_basis(
            self,
            request.controls.buffer_capacity(),
            &plan.graph_work,
            request.query.name(),
            execution,
        )?;
        let completed =
            complete_one_shot(&execution, self, plan, raw, authorization_work, read_proof)
                .map_err(|denial| map_open_one_shot_denial(denial, request.query.name()))?;
        let read_completion = completed.read.receipt().read_completion().clone();
        let layout = self.primary_provider.graph_ref().layout_ref();
        let recipe_owner = self
            .bridge
            .ordinary()
            .scoped_recipe_owner(retained_product.relational_basis().identity().branch_id());
        let footprint = WholeResultInvalidationRecipe::capture(
            &execution,
            recipe_owner,
            layout,
            request.query.name(),
            request.controls.request(),
            FootprintEvidence {
                result_set: completed.read.result_set_observation(),
                row_sources: completed.read.observed_sources(),
                wake_authorization: wake_selection.as_ref().map(|_| {
                    WakeAuthorization::from_read(&completed.authorization, &request.scope)
                }),
            },
        )
        .map_err(|stop| map_open_footprint_stop(stop, request.query.name()))?;
        if let Some(selection) = &wake_selection {
            selection
                .record_current_authority(
                    &execution,
                    &self.authorization_clock,
                    request.principal.clock(),
                    request.principal.valid_until(),
                    WakePolicyEvidence {
                        registry: &self.authorization,
                        read: &completed.authorization,
                        governance: &completed.governance,
                        principal: request.principal.principal_entity_id(),
                        scope: request.scope.entity_id(),
                    },
                )
                .map_err(|stop| map_open_footprint_stop(stop, request.query.name()))?;
            selection.install(&footprint);
        }
        let (rows, observed_sources, result_set_observation, receipt) =
            completed.read.into_whole_result_parts();
        let snapshot = WorthQueryApplicationWholeResultLiveSnapshot::new(
            rows,
            observed_sources,
            result_set_observation,
            receipt,
        );
        Ok(WorthQueryApplicationWholeResultLiveLease {
            runtime: super::LiveRuntimeCustody::Borrowed(self),
            termination_failed: false,
            query: request.query,
            scope: request.scope,
            parameters: request.parameters,
            controls: request.controls,
            opening_branch,
            opening_incarnation,
            opening_product: Some(retained_product),
            governance: completed.governance,
            basis: super::LiveBasisSlot(Some(basis)),
            read_completion: Some(read_completion),
            subscription: Some(subscription),
            wake_selection,
            resume_basis: None,
            footprint: Some(footprint),
            initial: Some(snapshot),
            _principal: PhantomData,
        })
    }
}
