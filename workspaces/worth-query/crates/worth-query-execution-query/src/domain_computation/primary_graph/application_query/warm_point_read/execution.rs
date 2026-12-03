//! Single-entry warm point-read fast path governed by `proofs/lean/warm_point_read/`
//! and `specs/quint/warm_point_read/`.
//!
//! Any miss, eligibility mismatch, expired authentication, branch/basis change,
//! principal revocation/tombstone, scope miss, or non-scalar field returns
//! `Err(WarmPointReadFallback)` so the caller falls back fail-closed to the
//! complete ordinary admission and execution pipeline.
use std::any::TypeId;
use std::sync::OnceLock;
use worth_foundational::facade::CanonicalDigestId;
use worth_query_admission::facade::{
    application_query::admit_application_query_parameters,
    authenticated_principal::{WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope},
};
use worth_query_declaration::facade::{
    application_query::{
        ApplicationQueryBinding, ApplicationQueryCardinality, ApplicationQueryDisclosurePosture,
        ApplicationQueryFieldScope, ApplicationQueryParameterSet, ApplicationQueryPrincipalScope,
        ApplicationQueryScopeBinding, ApplicationQueryScopeResolution,
    },
    application_schema::{
        fragment::RecordSelection as _, ApplicationReadableScalarValueBinding as _,
        ApplicationScalarValueBinding as _, ApplicationSchema, ApplicationStructuredValueBinding,
    },
};
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_execution_runtime::facade::ports::{
    AdvancementPhaseInternalPort as _, ProductBranchInternalPort as _,
};
use worth_query_installation::facade::{
    WorthQueryInstalledApplicationQueryAuthorization, WorthQueryInstalledApplicationQueryBinding,
};

use super::relational_read::{execute_single_entry_relational_read, WarmRelationalStep};
use super::WarmPointReadStandingCache;
use crate::domain_computation::primary_graph::{
    application_query::{
        admission_preparation::validate_admission_request,
        admitted_result::WorthQueryAdmittedDisclosedApplicationResult,
        WorthQueryApplicationProjection,
    },
    WorthQueryApplicationReadObservation, WorthQueryPrimaryGraphApplicationRuntime,
};

/// Carries the caller's scope selector back to the ordinary admission path
/// without requiring `Clone` on `Binding::ScopeBinding`.
pub enum WarmPointReadFallback<Schema, Binding>
where
    Schema: ApplicationSchema,
    Binding: ApplicationQueryBinding<Schema>,
{
    Unconsumed(Binding::ScopeBinding),
    ResolvedParts(
        <Binding::ScopeBinding as ApplicationQueryScopeBinding<Schema>>::Field,
        Option<<Binding::ScopeBinding as ApplicationQueryScopeBinding<Schema>>::Value>,
    ),
}

impl<Schema, Binding> WarmPointReadFallback<Schema, Binding>
where
    Schema: ApplicationSchema,
    Binding: ApplicationQueryBinding<Schema>,
    Binding::ScopeBinding: ApplicationQueryScopeResolution<Schema, Binding::PrincipalIdentity>,
{
    pub fn into_field_parts(
        self,
        principal_identity: &Binding::PrincipalIdentity,
    ) -> (
        <Binding::ScopeBinding as ApplicationQueryScopeBinding<Schema>>::Field,
        <Binding::ScopeBinding as ApplicationQueryScopeBinding<Schema>>::Value,
    ) {
        match self {
            Self::Unconsumed(scope) => scope.into_field_parts(principal_identity),
            Self::ResolvedParts(field, Some(value)) => (field, value),
            Self::ResolvedParts(field, None) => (
                field,
                Binding::ScopeBinding::request_principal_value(principal_identity)
                    .expect("principal scope provides request_principal_value"),
            ),
        }
    }
}

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    /// Attempts to serve an eligible public one-shot point read through a
    /// single `RelationalRuntime` entry using a positive standing admission.
    ///
    /// Returns `Err(WarmPointReadFallback)` on any miss, eligibility mismatch,
    /// security revocation, expiration, or scope miss so the caller falls back
    /// fail-closed to the complete ordinary admission and execution path.
    #[allow(clippy::too_many_arguments)]
    pub fn try_execute_warm_point_read<Binding>(
        &self,
        phase: &crate::domain_computation::primary_graph::WorthQueryAdvancementPhase<'_>,
        branch: crate::basis::WorthQueryProductBranch,
        retained: Option<&WorthQueryApplicationReadObservation>,
        binding: &WorthQueryInstalledApplicationQueryBinding<Schema, Binding>,
        external: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request_scope: &WorthQueryRequestScope,
        parameters: &ApplicationQueryParameterSet<Binding::Query>,
        scope_binding: Binding::ScopeBinding,
    ) -> Result<
        WorthQueryAdmittedDisclosedApplicationResult<
            Binding::Query,
            <Binding::ResultBinding as ApplicationStructuredValueBinding>::Value,
        >,
        WarmPointReadFallback<Schema, Binding>,
    >
    where
        Binding: ApplicationQueryBinding<Schema>,
        Binding::ScopeBinding: ApplicationQueryScopeResolution<Schema, Binding::PrincipalIdentity>,
        <Binding::ResultBinding as ApplicationStructuredValueBinding>::Value:
            WorthQueryApplicationProjection<Schema, Binding::Query>,
    {
        if !is_static_warm_point_read_eligible::<Schema, Binding>(binding) {
            return Err(WarmPointReadFallback::Unconsumed(scope_binding));
        }
        let Ok(execution) = phase.execution_request_for(&self.runtime.product_runtime) else {
            return Err(WarmPointReadFallback::Unconsumed(scope_binding));
        };
        if execution.consult().is_err() {
            return Err(WarmPointReadFallback::Unconsumed(scope_binding));
        }
        let Some(graph) = crate::domain_computation::primary_graph::WorthQueryApplicationRuntimeCore::primary_graph(&self.runtime) else {
            return Err(WarmPointReadFallback::Unconsumed(scope_binding));
        };
        if validate_admission_request(request_scope, binding.query().name()).is_err()
            || external.is_expired()
            || self.authentication_is_expired(external.valid_until())
        {
            return Err(WarmPointReadFallback::Unconsumed(scope_binding));
        }
        if let Some(obs) = retained {
            use worth_query_execution_lineage::facade::ports::ReadObservationInternalPort as _;
            if obs.runtime_authority() != self.runtime.authority_identity().as_u64()
                || obs.schema_binding() != &self.installed_schema.binding_identity()
            {
                return Err(WarmPointReadFallback::Unconsumed(scope_binding));
            }
        }
        let Some(params_digest) = resolve_parameters_digest(binding, parameters) else {
            return Err(WarmPointReadFallback::Unconsumed(scope_binding));
        };

        let mut scope_slot = Some(scope_binding);
        let mut fallback_parts = None;
        let step_result = self
            .runtime
            .product_runtime
            .with_admitted_product_occurrence(branch.occurrence(), |security_observation| {
                let security_rel_basis = security_observation.basis().relational_basis();
                let branch_id = security_rel_basis.identity().branch_id();
                let (data_observation, pinned_version) = match retained {
                    Some(obs) => {
                        use worth_query_execution_lineage::facade::ports::ReadObservationInternalPort as _;
                        let pinned_obs = obs.product_observation();
                        if pinned_obs.branch_identity() != security_observation.branch_identity() {
                            return None;
                        }
                        let ver = pinned_obs
                            .basis()
                            .relational_basis()
                            .observation()
                            .version_id();
                        (pinned_obs, Some(ver))
                    }
                    None => (security_observation, None),
                };
                let lookup_key = WarmPointReadStandingCache::lookup_view::<Binding>(
                    external.identity(),
                    binding.query().identity(),
                    &params_digest,
                    branch_id,
                    pinned_version,
                );
                let entry = self.warm_point_reads.lookup(&lookup_key)?;
                if external.binding_identity() != &entry.facts.schema_binding
                    || external.adapter_identity() != &entry.facts.adapter_identity
                    || external.attributes() != entry.facts.attributes.as_ref()
                {
                    self.warm_point_reads.evict(&lookup_key);
                    return None;
                }
                let (scope_field, raw_value) =
                    scope_slot.take().and_then(|s| s.into_request_parts())?;
                let encoded_scope = match &raw_value {
                    Some(value) => <<<Binding::ScopeBinding as ApplicationQueryScopeBinding<Schema>>::Field as worth_query_declaration::facade::application_schema::fragment::RecordSelection>::Binding>::encode(value).ok(),
                    None => Binding::PrincipalIdentityBinding::decode(
                        &entry.facts.principal_identity_value,
                    )
                    .ok()
                    .and_then(|id| Binding::ScopeBinding::request_principal_value(&id))
                    .and_then(|value| {
                        <<<Binding::ScopeBinding as ApplicationQueryScopeBinding<Schema>>::Field as worth_query_declaration::facade::application_schema::fragment::RecordSelection>::Binding>::encode(&value).ok()
                    }),
                };
                if scope_field.entity() != entry.plan.scope_entity_name.as_ref()
                    || scope_field.field() != entry.plan.scope_field_name.as_ref()
                {
                    fallback_parts = Some((scope_field, raw_value));
                    return None;
                }
                let Some(encoded_scope) = encoded_scope else {
                    fallback_parts = Some((scope_field, raw_value));
                    return None;
                };

                let data_rel_basis = data_observation.basis().relational_basis();
                let relational_step = graph.with_runtime(&execution, |relational| {
                    execute_single_entry_relational_read(
                        &execution,
                        relational,
                        security_rel_basis,
                        data_observation,
                        data_rel_basis,
                        pinned_version.is_some(),
                        &entry,
                        encoded_scope,
                    )
                });
                match relational_step {
                    WarmRelationalStep::Hit(output) => {
                        if let Some((new_ver, new_ref_gen)) = output.advance_security_version {
                            self.warm_point_reads.advance_verified_security_version(
                                &lookup_key,
                                new_ver,
                                new_ref_gen,
                                std::sync::Arc::clone(&output.basis_descriptor),
                                std::sync::Arc::clone(&output.product_selection),
                            );
                        }
                        fallback_parts = Some((scope_field, raw_value));
                        Some((entry, output))
                    }
                    WarmRelationalStep::EvictAndFallback => {
                        self.warm_point_reads.evict(&lookup_key);
                        fallback_parts = Some((scope_field, raw_value));
                        None
                    }
                    WarmRelationalStep::Fallback => {
                        fallback_parts = Some((scope_field, raw_value));
                        None
                    }
                }
            });

        let make_fallback = |scope_slot: Option<Binding::ScopeBinding>,
                             fallback_parts: Option<(
            <Binding::ScopeBinding as ApplicationQueryScopeBinding<Schema>>::Field,
            Option<<Binding::ScopeBinding as ApplicationQueryScopeBinding<Schema>>::Value>,
        )>| match (scope_slot, fallback_parts) {
            (Some(scope), _) => WarmPointReadFallback::Unconsumed(scope),
            (None, Some((field, value))) => WarmPointReadFallback::ResolvedParts(field, value),
            (None, None) => unreachable!("standard scope always populates fallback_parts"),
        };

        let Some((entry, output)) = step_result.ok().flatten() else {
            return Err(make_fallback(scope_slot, fallback_parts));
        };
        if validate_admission_request(request_scope, binding.query().name()).is_err()
            || external.is_expired()
            || self.authentication_is_expired(external.valid_until())
        {
            return Err(make_fallback(scope_slot, fallback_parts));
        }
        match self.finalize_warm_point_read_result::<Binding>(
            &execution,
            binding,
            external,
            request_scope,
            retained,
            entry,
            output,
        ) {
            Some(result) => Ok(result),
            None => Err(make_fallback(scope_slot, fallback_parts)),
        }
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "Static TypeId check ensures only standard Field/Principal scopes enter into_request_parts"
)]
fn is_static_warm_point_read_eligible<Schema, Binding>(
    binding: &WorthQueryInstalledApplicationQueryBinding<Schema, Binding>,
) -> bool
where
    Schema: ApplicationSchema,
    Binding: ApplicationQueryBinding<Schema>,
    <Binding::ResultBinding as ApplicationStructuredValueBinding>::Value:
        WorthQueryApplicationProjection<Schema, Binding::Query>,
{
    type ScopeField<S, B> =
        <<B as ApplicationQueryBinding<S>>::ScopeBinding as ApplicationQueryScopeBinding<S>>::Field;
    let scope_ty = TypeId::of::<Binding::ScopeBinding>();
    if scope_ty != TypeId::of::<ApplicationQueryFieldScope<ScopeField<Schema, Binding>>>()
        && scope_ty != TypeId::of::<ApplicationQueryPrincipalScope<ScopeField<Schema, Binding>>>()
    {
        return false;
    }
    if <<Binding::ResultBinding as ApplicationStructuredValueBinding>::Value as WorthQueryApplicationProjection<Schema, Binding::Query>>::PROJECTS_PERSISTENT_NAMES {
        return false;
    }
    let query = binding.query();
    if !matches!(
        query.authorization(),
        WorthQueryInstalledApplicationQueryAuthorization::Public
    ) || !matches!(
        query.disclosure().posture(),
        ApplicationQueryDisclosurePosture::Public
    ) || !query.disclosure().rules().is_empty()
    {
        return false;
    }
    let read_graph = query.read_graph();
    read_graph.cardinality() == ApplicationQueryCardinality::ExactlyOne
        && read_graph.managed_index_selection().is_none()
        && read_graph.orbit().is_none()
        && read_graph.component_selection().is_none()
        && read_graph.predicates().is_empty()
        && read_graph.relations().is_empty()
        && read_graph.root_paths().is_empty()
        && read_graph.ordering().is_empty()
}

fn resolve_parameters_digest<Schema, Binding>(
    binding: &WorthQueryInstalledApplicationQueryBinding<Schema, Binding>,
    parameters: &ApplicationQueryParameterSet<Binding::Query>,
) -> Option<CanonicalDigestId>
where
    Schema: ApplicationSchema,
    Binding: ApplicationQueryBinding<Schema>,
{
    if parameters.bindings().is_empty() && binding.query().parameters().is_empty() {
        static EMPTY_DIGEST: OnceLock<CanonicalDigestId> = OnceLock::new();
        if let Some(digest) = EMPTY_DIGEST.get() {
            return Some(*digest);
        }
        let admitted =
            admit_application_query_parameters(binding.query(), parameters.clone()).ok()?;
        let digest = *admitted.identity();
        let _ = EMPTY_DIGEST.set(digest);
        return Some(digest);
    }
    let admitted = admit_application_query_parameters(binding.query(), parameters.clone()).ok()?;
    Some(*admitted.identity())
}
