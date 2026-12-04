use super::super::super::admit_live_managed_basis;
use super::super::super::lease::validation::open_denial;
use super::super::super::lease::validation::open_read_denial;
use super::super::super::outcome::WorthQueryApplicationLiveOpenDenialKind;
use super::super::denial::map_open_branch_admission_denial;
use super::super::denial::map_open_footprint_stop;
use super::super::denial::map_open_live_admission_denial;
use super::super::denial::map_open_one_shot_denial;
use super::super::recipe::WholeResultInvalidationRecipe;
use super::super::WorthQueryApplicationWholeResultLiveSnapshot;
use super::*;
use crate::domain_computation::primary_graph::application_query::authorized_read::execute_authorized_read;
use crate::domain_computation::primary_graph::application_query::authorized_read::refresh_governed_authorization;
use crate::domain_computation::primary_graph::application_query::one_shot::outcome::complete_one_shot;
use crate::domain_computation::primary_graph::application_query::read_execution::persistent_names::observe_persistent_names;
use crate::domain_computation::primary_graph::application_query::read_execution::read_bounded_root_rows;
use crate::domain_computation::primary_graph::application_query::WorthQueryApplicationQueryControls;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use std::marker::PhantomData;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub(super) fn open_whole_result_live_with_governance<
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
        // Open the commit-aligned live delivery subscription BEFORE executing
        // the initial read, then immediately re-observe World head so a commit
        // that published & retired an unowned partition before `subscribe_funded`
        // can never silently vanish behind a freshly stamped partition.
        let subscription = self
            .primary_provider
            .live_delivery_ref()
            .subscribe_funded(
                &execution,
                retained_product.observation(),
                request.controls.delivery_options(),
                request.controls.wake().cloned(),
                self.bridge.ordinary(),
            )
            .map_err(|denial| map_open_live_admission_denial(denial, request.query.name()))?;
        let current_head = self
            .product_runtime
            .admit_product_branch(&opening_branch)
            .map_err(|cause| map_open_branch_admission_denial(cause, request.query.name()))?;
        if current_head.observation().lifecycle_incarnation() != opening_incarnation
            || current_head.observation().selected_commit()
                != retained_product.observation().selected_commit()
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
            completed.read.result_set_observation(),
            completed.read.observed_sources(),
        )
        .map_err(|stop| map_open_footprint_stop(stop, request.query.name()))?;
        let (rows, observed_sources, result_set_observation, receipt) =
            completed.read.into_whole_result_parts();
        let snapshot = WorthQueryApplicationWholeResultLiveSnapshot::new(
            rows,
            observed_sources,
            result_set_observation,
            receipt,
        );
        Ok(WorthQueryApplicationWholeResultLiveLease {
            runtime: super::super::LiveRuntimeCustody::Borrowed(self),
            termination_failed: false,
            query: request.query,
            scope: request.scope,
            parameters: request.parameters,
            controls: request.controls,
            opening_branch,
            opening_incarnation,
            opening_product: Some(retained_product),
            governance: completed.governance,
            basis: super::super::LiveBasisSlot(Some(basis)),
            read_completion: Some(read_completion),
            subscription: Some(subscription),
            resume_basis: None,
            footprint: Some(footprint),
            initial: Some(snapshot),
            _principal: PhantomData,
        })
    }
}
