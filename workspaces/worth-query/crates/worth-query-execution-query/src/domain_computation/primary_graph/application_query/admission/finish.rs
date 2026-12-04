use worth_query_admission::facade::{
    application_query::WorthQueryAdmittedApplicationQueryParameters,
    graph_obligation::{WorthQueryAdmittedGraphWorkPlan, WorthQueryGraphWorkIntent},
};
use worth_query_admission::integration::{
    admit_application_query_graph_work, derive_graph_read_access_requirements_for_contract,
    review_application_query_graph_work, select_installed_graph_obligations,
    WorthQueryReviewedApplicationQueryGraphWork,
};
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution_attempt::facade::ports::AuthenticatedPrincipalInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_installation::facade::{
    WorthQueryCanonicalWorkPhases, WorthQueryInstalledApplicationQuery,
    WorthQueryInstalledGraphObligationSetIdentity,
};
use worth_relational::facade::indexes::DerivedIndexId;

mod admitted_graph;
mod continuation_index;
mod ordinary;
mod prepared_permission;
mod readmitted;
use continuation_index::continuation_index_id;

use super::denial::{denial, graph_work_denial};
use crate::domain_computation::primary_graph::application_query::{
    admission_preparation::validate_admission_request,
    basis::WorthQueryApplicationQueryBasisCustody,
    controls::WorthQueryApplicationQueryBasis,
    disclosure::{
        compile_funded_disclosure_contract, FundedDisclosureCompilationDenial,
        FundedDisclosureContract, WorthQueryAdmittedApplicationDisclosureContract,
        WorthQueryPendingApplicationQueryGovernance,
    },
    execution_shape::validate_one_shot_shape,
    graph_read_plan_binding::WorthQueryQueryIndexPosture,
    runtime_support::primary_graph_support_inventory,
    WorthQueryAdmittedApplicationQueryPlan, WorthQueryApplicationQueryAccessContext,
    WorthQueryApplicationQueryAdmissionDenial, WorthQueryApplicationQueryAdmissionDenialKind,
    WorthQueryApplicationQueryControls,
};
use crate::domain_computation::primary_graph::{
    WorthQueryPrimaryGraph, WorthQueryPrimaryGraphApplicationRuntime,
};
use crate::domain_computation::provider_session::{
    WorthQueryGraphWorkAccessContextAffinity, WorthQueryManagedGraphWorkSession,
};

struct PreparedApplicationQueryGraphWork {
    plan: WorthQueryAdmittedGraphWorkPlan,
    obligation_identity: WorthQueryInstalledGraphObligationSetIdentity,
    disclosure: FundedDisclosureContract,
    canonical_work: WorthQueryCanonicalWorkPhases,
    continuation_index_id: Option<DerivedIndexId>,
}

struct ReviewedApplicationQueryGraphWork {
    work: WorthQueryReviewedApplicationQueryGraphWork,
    obligation_identity: WorthQueryInstalledGraphObligationSetIdentity,
}

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    fn finish_application_query_admission_with_basis<
        'a,
        Query,
        Parameters,
        QueryResult,
        Principal,
        PrincipalIdentity,
        Scope,
        AdmitBasis,
    >(
        &'a self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        query: &'a WorthQueryInstalledApplicationQuery<
            Schema,
            Query,
            Parameters,
            QueryResult,
            Scope,
        >,
        access: &WorthQueryApplicationQueryAccessContext<
            'a,
            Schema,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
        parameters: WorthQueryAdmittedApplicationQueryParameters,
        controls: WorthQueryApplicationQueryControls<'a, Schema>,
        pending_governance: Option<WorthQueryPendingApplicationQueryGovernance>,
        admit_basis: AdmitBasis,
    ) -> Result<
        WorthQueryAdmittedApplicationQueryPlan<
            'a,
            Schema,
            Query,
            Parameters,
            QueryResult,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
        WorthQueryApplicationQueryAdmissionDenial,
    >
    where
        AdmitBasis: FnOnce(
            WorthQueryApplicationQueryBasis,
            &crate::basis::WorthQueryProductObservationLease,
        ) -> Result<
            (
                WorthQueryApplicationQueryBasisCustody,
                WorthQueryQueryIndexPosture,
            ),
            WorthQueryApplicationQueryAdmissionDenial,
        >,
    {
        let graph = self.runtime.primary_graph().ok_or_else(|| {
            denial(
                WorthQueryApplicationQueryAdmissionDenialKind::StaleScope,
                query.name(),
            )
        })?;
        let prepared = self.prepare_application_query_graph_work(
            execution,
            query,
            &parameters,
            &controls,
            graph,
        )?;
        validate_admission_request(controls.request_scope(), query.name())?;
        let (basis_selection, security_product, controls) = controls.into_admission_parts();
        let (basis, index_posture) = admit_basis(basis_selection, &security_product)?;
        validate_admission_request(controls.request_scope(), query.name())?;
        let mut graph_work = self.start_application_query_graph_work(
            prepared.plan,
            &prepared.obligation_identity,
            query,
            access,
            pending_governance.as_ref(),
            &basis,
            &security_product,
            graph,
        )?;
        let authorities = self.admit_application_query_authorities(
            execution,
            &mut graph_work,
            &basis,
            &security_product,
            &index_posture,
            query,
            access,
            &parameters,
            pending_governance,
            prepared.disclosure,
        )?;
        Ok(WorthQueryAdmittedApplicationQueryPlan {
            history_metadata: None,
            planned_batch_item: None,
            retain_expression_context: false,
            retain_projection_for_inspection: false,
            root_window: None,
            runtime_authority: self.runtime.authority_identity(),
            graph_authority_identity: self
                .runtime
                .primary_graph_authority()
                .authority_identity()
                .to_string(),
            provider_identity: self
                .runtime
                .primary_graph_authority()
                .provider_identity()
                .to_string(),
            query,
            principal: access.principal(),
            scope: access.scope(),
            scope_read: None,
            parameters,
            controls,
            canonical_work: prepared.canonical_work,
            continuation_index_id: prepared.continuation_index_id,
            continuation_state: None,
            basis,
            index_posture,
            security_product,
            graph_work,
            authorization: authorities.authorization,
            authorization_work: authorities.authorization_work,
            exact_access_snapshot: authorities.exact_access_snapshot,
            governance: authorities.governance,
            selected_access: None,
        })
    }

    fn prepare_application_query_graph_work<Query, Parameters, QueryResult, Scope>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        query: &WorthQueryInstalledApplicationQuery<Schema, Query, Parameters, QueryResult, Scope>,
        parameters: &WorthQueryAdmittedApplicationQueryParameters,
        controls: &WorthQueryApplicationQueryControls<'_, Schema>,
        graph: &WorthQueryPrimaryGraph,
    ) -> Result<PreparedApplicationQueryGraphWork, WorthQueryApplicationQueryAdmissionDenial> {
        let lane = controls.lane();
        let max_results = controls.maximum_result_count().get();
        let (reviewed, cached_continuation) = match self.reviewed_query_work.get(
            query.identity(),
            lane,
            max_results,
            parameters.identity(),
        ) {
            Some(cached) => (
                ReviewedApplicationQueryGraphWork {
                    work: cached.work,
                    obligation_identity: cached.obligation_identity,
                },
                Some(cached.continuation_index_id),
            ),
            None => (
                self.review_application_query_graph_work(query, parameters, controls, graph)?,
                None,
            ),
        };
        let canonical_work = WorthQueryCanonicalWorkPhases::new(
            query.installation_canonical_work(),
            parameters
                .canonical_basis()
                .work()
                .combine(reviewed.work.review().requirements().canonical_work()),
            worth_query_installation::facade::WorthQueryCanonicalWorkEvidence::zero(),
            worth_query_installation::facade::WorthQueryCanonicalWorkEvidence::zero(),
            worth_query_installation::facade::WorthQueryCanonicalWorkEvidence::zero(),
        );
        if let Some(denial) = reviewed.work.review().denial() {
            return Err(WorthQueryApplicationQueryAdmissionDenial::new(
                WorthQueryApplicationQueryAdmissionDenialKind::GraphReadPlan(denial.kind()),
                query.name(),
            ));
        }
        let continuation_index_id = match cached_continuation {
            Some(id) => id,
            None => {
                let id = continuation_index_id(query, controls, graph)?;
                self.reviewed_query_work.remember(
                    query.identity(),
                    lane,
                    max_results,
                    parameters.identity(),
                    crate::domain_computation::primary_graph::application_query::reviewed_work_reuse::CachedReviewedQueryWork {
                        work: reviewed.work.clone(),
                        obligation_identity: reviewed.obligation_identity.clone(),
                        continuation_index_id: id,
                    },
                );
                id
            }
        };
        let plan =
            admit_application_query_graph_work(reviewed.work, &self.graph_work_resource_support())
                .map_err(|denial| graph_work_denial(format!("{}: {denial:?}", query.name())))?;
        validate_one_shot_shape(query)?;
        let disclosure =
            compile_funded_disclosure_contract(query, graph.layout_ref(), execution).map_err(
                |cause| match cause {
                    FundedDisclosureCompilationDenial::Contract(denial) => {
                        WorthQueryApplicationQueryAdmissionDenial::new(
                            WorthQueryApplicationQueryAdmissionDenialKind::DisclosureContractInvalid,
                            denial.subject(),
                        )
                    }
                    FundedDisclosureCompilationDenial::Cancelled => {
                        denial(WorthQueryApplicationQueryAdmissionDenialKind::Cancelled, query.name())
                    }
                    FundedDisclosureCompilationDenial::DeadlineExceeded => denial(
                        WorthQueryApplicationQueryAdmissionDenialKind::DeadlineExceeded,
                        query.name(),
                    ),
                    FundedDisclosureCompilationDenial::WorkExhausted => denial(
                        WorthQueryApplicationQueryAdmissionDenialKind::WorkLimitExceeded,
                        query.name(),
                    ),
                    FundedDisclosureCompilationDenial::MemoryExhausted => denial(
                        WorthQueryApplicationQueryAdmissionDenialKind::ReadmissionPreparationMemoryExhausted,
                        query.name(),
                    ),
                },
            )?;
        Ok(PreparedApplicationQueryGraphWork {
            plan,
            obligation_identity: reviewed.obligation_identity,
            disclosure,
            canonical_work,
            continuation_index_id,
        })
    }

    fn review_application_query_graph_work<Query, Parameters, QueryResult, Scope>(
        &self,
        query: &WorthQueryInstalledApplicationQuery<Schema, Query, Parameters, QueryResult, Scope>,
        parameters: &WorthQueryAdmittedApplicationQueryParameters,
        controls: &WorthQueryApplicationQueryControls<'_, Schema>,
        graph: &WorthQueryPrimaryGraph,
    ) -> Result<ReviewedApplicationQueryGraphWork, WorthQueryApplicationQueryAdmissionDenial> {
        let requirements = derive_graph_read_access_requirements_for_contract(
            query.read_family_binding().planning_contract(),
            controls.lane(),
            controls.maximum_result_count().get(),
            parameters.identity(),
            query.canonical_work_policy().admission_planning(),
        )
        .map_err(|_| {
            denial(
                WorthQueryApplicationQueryAdmissionDenialKind::CanonicalWorkDenied,
                query.name(),
            )
        })?;
        let inventory = primary_graph_support_inventory(
            query.read_graph(),
            graph.layout_ref(),
            query.continuation(),
            query.live(),
            &requirements,
        ).map_err(|_| denial(WorthQueryApplicationQueryAdmissionDenialKind::ReadmissionPreparationMemoryExhausted, query.name()))?;
        let obligations = query.retain_graph_obligations_for_admission();
        let obligation_identity = obligations.identity().clone();
        let selected = select_installed_graph_obligations(
            obligations,
            WorthQueryGraphWorkIntent::application_query_read(),
        )
        .map_err(|denial| graph_work_denial(format!("{}: {denial:?}", query.name())))?;
        let work = review_application_query_graph_work(selected, requirements, inventory)
            .map_err(|denial| graph_work_denial(format!("{}: {denial:?}", query.name())))?;
        Ok(ReviewedApplicationQueryGraphWork {
            work,
            obligation_identity,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn start_application_query_graph_work<
        Query,
        Parameters,
        QueryResult,
        Principal,
        PrincipalIdentity,
        Scope,
    >(
        &self,
        plan: WorthQueryAdmittedGraphWorkPlan,
        obligation_identity: &WorthQueryInstalledGraphObligationSetIdentity,
        query: &WorthQueryInstalledApplicationQuery<Schema, Query, Parameters, QueryResult, Scope>,
        access: &WorthQueryApplicationQueryAccessContext<
            '_,
            Schema,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
        pending_governance: Option<&WorthQueryPendingApplicationQueryGovernance>,
        basis: &super::super::basis::WorthQueryApplicationQueryBasisCustody,
        security_product: &crate::basis::WorthQueryProductObservationLease,
        graph: &WorthQueryPrimaryGraph,
    ) -> Result<WorthQueryManagedGraphWorkSession, WorthQueryApplicationQueryAdmissionDenial> {
        let capability_identity = pending_governance
            .map(WorthQueryPendingApplicationQueryGovernance::installed_capability_identity);
        let affinity = capability_identity.map_or_else(
            || WorthQueryGraphWorkAccessContextAffinity::entity(access.scope().entity_id()),
            |identity| {
                WorthQueryGraphWorkAccessContextAffinity::governed_entity(
                    access.scope().entity_id(),
                    identity,
                )
            },
        );
        WorthQueryManagedGraphWorkSession::start_query(
            plan,
            self.runtime.authority_identity(),
            query.binding_identity(),
            obligation_identity,
            query.authority_identity(),
            access.principal().principal_entity_id(),
            affinity,
            basis.identity(),
            basis.retained_product(),
            security_product,
            self.graph_work_provider_identity(),
            graph.product_read_session_port(),
        )
        .map_err(|denial| graph_work_denial(format!("{}: {denial:?}", query.name())))
    }
}
