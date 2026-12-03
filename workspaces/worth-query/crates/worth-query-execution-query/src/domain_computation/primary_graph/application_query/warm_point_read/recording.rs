//! Eligibility check and positive-only standing admission recording for
//! eligible public one-shot point reads (`proofs/lean/warm_point_read/`).
use std::sync::Arc;
use worth_query_admission::facade::application_query::WorthQueryApplicationQueryLane;
use worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal;
use worth_query_declaration::facade::{
    application_query::{
        ApplicationQueryBinding, ApplicationQueryCardinality, ApplicationQueryDisclosurePosture,
    },
    application_schema::{
        fragment::RecordSelection as _, ApplicationScalarValueBinding as _, ApplicationSchema,
        ApplicationStructuredValueBinding,
    },
    authentication::WorthQueryExternalPrincipalIdentityBinding,
};
use worth_query_execution_attempt::facade::ports::AuthenticatedPrincipalInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_execution_runtime::facade::ports::{
    AdvancementPhaseInternalPort as _, ProductObservationLeaseInternalPort as _,
};
use worth_query_installation::facade::{
    WorthQueryInstalledApplicationQueryAuthorization, WorthQueryInstalledApplicationQueryBinding,
};
use worth_relational::facade::{history::BranchId, identity::VersionId};

use super::{
    PreLoweredPointReadPlan, RetainedStandingDecisionFacts, StandingPointReadEntry,
    WarmPointReadStandingCache,
};
use crate::domain_computation::authorization::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use crate::domain_computation::primary_graph::{
    application_query::{
        disclosure::WorthQueryApplicationQueryGovernance,
        one_shot::{
            denial::authorization_denial, WorthQueryApplicationOneShotDenial,
            WorthQueryApplicationOneShotResult,
        },
        read_execution::tree_materialization::projection_scope,
        WorthQueryAdmittedApplicationQueryPlan, WorthQueryApplicationProjection,
    },
    WorthQueryPrimaryGraphApplicationRuntime,
};

struct PendingWarmPointReadCandidate {
    branch: BranchId,
    pinned_version: Option<VersionId>,
    facts: RetainedStandingDecisionFacts,
    scope_entity_name: Arc<str>,
    scope_field_name: Arc<str>,
    scope_field_layout: Arc<crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryFieldLayout>,
    resolution_context:
        crate::domain_computation::primary_graph::WorthQueryInstalledEntityResolutionContext,
    projection_scope: worth_relational::facade::runtime::ProjectionAspectScope,
    projection_fields: Arc<[worth_query_installation::facade::WorthQueryInstalledGraphProjection]>,
    projection_contract_revisions: Arc<[worth_foundational::facade::AspectContractRevision]>,
    query_name: Arc<str>,
    query_identifier: Arc<String>,
    graph_authority_identity: Arc<str>,
    provider_identity: Arc<str>,
    canonical_work: worth_query_installation::facade::WorthQueryCanonicalWorkPhases,
    disclosure_receipt:
        crate::domain_computation::primary_graph::application_query::disclosure::WorthQueryApplicationDisclosureReceipt,
    binding_observation:
        Option<worth_query_installation::facade::WorthQueryInstalledApplicationQueryBindingObservation>,
    admitted_parameters:
        worth_query_admission::facade::application_query::WorthQueryAdmittedApplicationQueryParameters,
}

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    /// Executes an admitted ordinary one-shot query binding, and on success
    /// records a positive-only standing point-read entry when eligible.
    pub fn execute_application_query_one_shot_for_binding<Binding>(
        &self,
        phase: &crate::domain_computation::primary_graph::WorthQueryAdvancementPhase<'_>,
        binding: &WorthQueryInstalledApplicationQueryBinding<Schema, Binding>,
        external: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        is_pinned: bool,
        plan: WorthQueryAdmittedApplicationQueryPlan<
            '_,
            Schema,
            Binding::Query,
            <Binding::ParameterBinding as ApplicationStructuredValueBinding>::Value,
            <Binding::ResultBinding as ApplicationStructuredValueBinding>::Value,
            Binding::Principal,
            Binding::PrincipalIdentity,
            <Binding::ScopeBinding as worth_query_declaration::facade::application_query::ApplicationQueryScopeBinding<Schema>>::Scope,
        >,
    ) -> Result<
        WorthQueryApplicationOneShotResult<
            Binding::Query,
            <Binding::ResultBinding as ApplicationStructuredValueBinding>::Value,
        >,
        WorthQueryApplicationOneShotDenial,
    >
    where
        Binding: ApplicationQueryBinding<Schema>,
        <Binding::ResultBinding as ApplicationStructuredValueBinding>::Value:
            WorthQueryApplicationProjection<Schema, Binding::Query>,
    {
        let request = match phase.execution_request_for(&self.runtime.product_runtime) {
            Ok(request) => request,
            Err(_) => {
                return Err(authorization_denial(
                    crate::domain_computation::authorization::WorthQueryOperationAuthorizationDenial::new(
                        crate::domain_computation::authorization::WorthQueryOperationAuthorizationDenialKind::Refused(
                            AuthorizationRefusal::ForeignPhase,
                        ),
                        "phase-custody",
                    ),
                    plan.query.name(),
                ));
            }
        };
        let candidate =
            self.capture_standing_point_read_candidate::<Binding>(external, is_pinned, &plan);
        let result = self.execute_application_query_one_shot_with_request(&request, plan)?;
        // Positive-only cache insertion (`NoNegativeCacheEntry`).
        if let Some(candidate) = candidate {
            let params_id = *candidate.admitted_parameters.identity();
            let branch_arc = Arc::new(candidate.branch);
            let lookup = WarmPointReadStandingCache::lookup_view::<Binding>(
                external.identity(),
                binding.query().identity(),
                &params_id,
                branch_arc.as_ref(),
                candidate.pinned_version,
            );
            let branch_name_arc: Arc<str> = Arc::from(branch_arc.0.as_str());
            let query_identity = binding.query().identity().clone();
            let plan = PreLoweredPointReadPlan {
                query_identity,
                parameter_binding_identity: params_id,
                scope_entity_name: candidate.scope_entity_name,
                scope_field_name: candidate.scope_field_name,
                scope_entity_kind: candidate.scope_field_layout.entity_kind,
                scope_equality_index_id: candidate
                    .scope_field_layout
                    .equality_index_id
                    .expect("eligible point read verified equality index"),
                scope_field_layout: candidate.scope_field_layout,
                resolution_context: candidate.resolution_context,
                projection_scope: candidate.projection_scope,
                projection_fields: candidate.projection_fields,
                projection_contract_revisions: candidate.projection_contract_revisions,
                query_name: candidate.query_name,
                query_identifier: candidate.query_identifier,
                branch_arc: Arc::clone(&branch_arc),
                branch_name_arc,
                graph_authority_identity: candidate.graph_authority_identity,
                provider_identity: candidate.provider_identity,
                canonical_work: candidate.canonical_work,
                template_completion: result.receipt().read_completion().clone(),
                disclosure_receipt: candidate.disclosure_receipt,
                binding_observation: candidate.binding_observation,
                admitted_parameters: candidate.admitted_parameters,
            };
            self.warm_point_reads.insert(
                &lookup,
                StandingPointReadEntry {
                    facts: candidate.facts,
                    plan,
                },
            );
        }
        Ok(result)
    }

    fn capture_standing_point_read_candidate<Binding>(
        &self,
        external: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        is_pinned: bool,
        plan: &WorthQueryAdmittedApplicationQueryPlan<
            '_,
            Schema,
            Binding::Query,
            <Binding::ParameterBinding as ApplicationStructuredValueBinding>::Value,
            <Binding::ResultBinding as ApplicationStructuredValueBinding>::Value,
            Binding::Principal,
            Binding::PrincipalIdentity,
            <Binding::ScopeBinding as worth_query_declaration::facade::application_query::ApplicationQueryScopeBinding<Schema>>::Scope,
        >,
    ) -> Option<PendingWarmPointReadCandidate>
    where
        Binding: ApplicationQueryBinding<Schema>,
        <Binding::ResultBinding as ApplicationStructuredValueBinding>::Value:
            WorthQueryApplicationProjection<Schema, Binding::Query>,
    {
        if !is_plan_eligible_for_warm_point_read::<Schema, Binding>(plan) {
            return None;
        }
        let graph = crate::domain_computation::primary_graph::WorthQueryApplicationRuntimeCore::primary_graph(&self.runtime)?;
        let layout = graph.layout_ref();
        let scope_field = Binding::scope_field();
        let field_layout = layout.equality_field(
            scope_field.entity(),
            scope_field.aspect(),
            scope_field.field(),
        )?;
        field_layout.equality_index_id?;
        let principal_layout = layout.principal_binding(plan.principal.binding())?;
        let expected_external_identity =
            WorthQueryExternalPrincipalIdentityBinding::encode(external.identity()).ok()?;
        let principal_identity_value =
            Binding::PrincipalIdentityBinding::encode(plan.principal.principal_identity()).ok()?;

        let projections = plan.query.read_graph().projections();
        let projection_refs: Vec<_> = projections.iter().collect();
        let mut revisions = Vec::with_capacity(projections.len());
        for field in projections {
            let revision = layout
                .aspect_contract(field.entity(), field.aspect_key())?
                .revision();
            revisions.push(revision);
        }
        let security_version = plan.security_product.relational_basis().observation().version_id();
        let pinned_version = is_pinned.then_some(plan.basis.version_id());

        Some(PendingWarmPointReadCandidate {
            branch: plan.basis.identity().branch_id().clone(),
            pinned_version,
            facts: RetainedStandingDecisionFacts {
                external_identity: external.identity().clone(),
                schema_binding: plan.principal.binding_identity().clone(),
                adapter_identity: external.adapter_identity().clone(),
                attributes: Arc::from(external.attributes().to_vec()),
                principal_binding_name: Arc::from(plan.principal.binding()),
                principal_layout: Arc::new(principal_layout.clone()),
                expected_external_identity,
                principal_identity_value,
                mapping_entity_id: plan.principal.mapping_entity_id(),
                target_relation_id: plan.principal.target_relation_id(),
                principal_entity_id: plan.principal.principal_entity_id(),
                freshness: plan.principal.freshness().clone(),
                last_verified_security_version: security_version,
                cached_reference_generation: plan
                    .security_product
                    .observation()
                    .reference_generation()
                    .get(),
                cached_basis_descriptor: Arc::new(plan.basis.identity().descriptor().clone()),
                cached_product_selection: Arc::new(
                    crate::basis::WorthQueryProductBranchReadIdentity::from_observation(
                        plan.security_product.observation(),
                    ),
                ),
            },
            scope_entity_name: Arc::from(scope_field.entity()),
            scope_field_name: Arc::from(scope_field.field()),
            scope_field_layout: Arc::new(field_layout.clone()),
            resolution_context: graph.retain_entity_resolution_context(),
            projection_scope: projection_scope(&projection_refs),
            projection_fields: Arc::from(projections.to_vec()),
            projection_contract_revisions: Arc::from(revisions),
            query_name: Arc::from(plan.query.name()),
            query_identifier: Arc::new(plan.query.name().to_owned()),
            graph_authority_identity: Arc::from(plan.graph_authority_identity.as_str()),
            provider_identity: Arc::from(plan.provider_identity.as_str()),
            canonical_work: plan.canonical_work,
            disclosure_receipt: plan.governance.receipt(),
            binding_observation: plan.query.binding_observation().cloned(),
            admitted_parameters: plan.parameters.clone(),
        })
    }
}

fn is_plan_eligible_for_warm_point_read<Schema, Binding>(
    plan: &WorthQueryAdmittedApplicationQueryPlan<
        '_,
        Schema,
        Binding::Query,
        <Binding::ParameterBinding as ApplicationStructuredValueBinding>::Value,
        <Binding::ResultBinding as ApplicationStructuredValueBinding>::Value,
        Binding::Principal,
        Binding::PrincipalIdentity,
        <Binding::ScopeBinding as worth_query_declaration::facade::application_query::ApplicationQueryScopeBinding<Schema>>::Scope,
    >,
) -> bool
where
    Schema: ApplicationSchema,
    Binding: ApplicationQueryBinding<Schema>,
    <Binding::ResultBinding as ApplicationStructuredValueBinding>::Value:
        WorthQueryApplicationProjection<Schema, Binding::Query>,
{
    if plan.controls.lane() != WorthQueryApplicationQueryLane::OneShot
        || plan.retain_expression_context
        || plan.retain_projection_for_inspection
        || plan.root_window.is_some()
        || plan.history_metadata.is_some()
        || plan.planned_batch_item.is_some()
        || !matches!(plan.governance, WorthQueryApplicationQueryGovernance::Public)
        || <<Binding::ResultBinding as ApplicationStructuredValueBinding>::Value as WorthQueryApplicationProjection<Schema, Binding::Query>>::PROJECTS_PERSISTENT_NAMES
    {
        return false;
    }
    if !matches!(
        plan.query.authorization(),
        WorthQueryInstalledApplicationQueryAuthorization::Public
    ) {
        return false;
    }
    if !matches!(
        plan.query.disclosure().posture(),
        ApplicationQueryDisclosurePosture::Public
    ) || !plan.query.disclosure().rules().is_empty()
    {
        return false;
    }
    let read_graph = plan.query.read_graph();
    if read_graph.cardinality() != ApplicationQueryCardinality::ExactlyOne
        || read_graph.managed_index_selection().is_some()
        || read_graph.orbit().is_some()
        || read_graph.component_selection().is_some()
        || !read_graph.predicates().is_empty()
        || !read_graph.relations().is_empty()
        || !read_graph.root_paths().is_empty()
        || !read_graph.ordering().is_empty()
        || read_graph.root_entity() != Binding::scope_field().entity()
    {
        return false;
    }
    read_graph
        .projections()
        .iter()
        .all(|field| !field.is_relation_field() && field.parent_path() == "root")
}
