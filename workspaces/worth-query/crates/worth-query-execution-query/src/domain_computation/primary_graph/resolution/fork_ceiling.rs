//! Who a fork's operation may act as: the principal must still be one in live
//! production, and so must every forker the fork descends from.
use super::admitted::AdmittedPrincipalResolutionStop as Stop;
use super::*;
use crate::domain_computation::primary_graph::index_currency::{
    ensure_selected_field_indexes_admitted, SelectedFieldIndexAdmissionStop,
};
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use worth_foundational::facade::ForkPrincipalPolicy;
use worth_query_declaration::facade::authentication::WorthQueryExternalPrincipalIdentity;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionRefusalKind as PrincipalRefusal;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_relational::facade::branch::AdmittedRelationalBranchBasis;
use worth_relational::facade::identity::{EntityId, KindId};
use worth_relational::facade::indexes::BoundedEntityFieldLookupDenialKind;

/// One committed basis an identity is resolved at.
pub struct IdentityBasis<'a> {
    pub execution: &'a worth_execution::ExecutionRequest<'a, 'a>,
    pub relational: &'a RelationalRuntime,
    pub basis: &'a AdmittedRelationalBranchBasis,
    pub snapshot: &'a SnapshotHandle,
}

impl IdentityBasis<'_> {
    /// The enabled principal `identity` names among principals of `kind`.
    pub fn principal_of_kind<Schema: ApplicationSchema>(
        &self,
        application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        identity: &WorthQueryExternalPrincipalIdentity,
        kind: KindId,
    ) -> Result<Option<EntityId>, WorthQueryPrincipalResolutionDenial> {
        let graph = application.primary_provider.graph_ref();
        if let Some((binding, subject)) = graph
            .layout_ref()
            .global_principal_subjects()
            .find(|(_, subject)| subject.kind == kind)
        {
            let source = application.global_principals.get().ok_or_else(|| {
                resolution_denial(
                    WorthQueryPrincipalResolutionDenialKind::Refused(
                        PrincipalRefusal::BindingNotInstalled,
                    ),
                    binding,
                )
            })?;
            let mode = WorthQueryPrincipalResolutionMode::Ordinary;
            let principal = match source.resolve_current(
                self.execution,
                &subject.global_binding,
                identity,
                mode,
            ) {
                Ok((principal, _)) => principal,
                Err(denial)
                    if matches!(
                        denial.kind(),
                        WorthQueryPrincipalResolutionDenialKind::Refused(
                            PrincipalRefusal::UnknownPrincipal
                                | PrincipalRefusal::DisabledPrincipal
                        )
                    ) =>
                {
                    return Ok(None)
                }
                Err(denial) => return Err(denial),
            };
            return match self.global_grant_subject(
                graph.layout_ref(),
                subject,
                &principal.identity,
                binding,
                mode,
            ) {
                Ok(entity) => Ok(Some(entity)),
                Err(denial)
                    if matches!(
                        denial.kind(),
                        WorthQueryPrincipalResolutionDenialKind::Refused(
                            PrincipalRefusal::MissingPrincipalTarget
                        )
                    ) =>
                {
                    Ok(None)
                }
                Err(denial) => Err(denial),
            };
        }
        for (binding, layout) in graph.layout_ref().principal_bindings() {
            if layout.principal_kind != kind {
                continue;
            }
            if let Some(entity) = self.principal(application, identity, binding, layout)? {
                return Ok(Some(entity));
            }
        }
        Ok(None)
    }

    /// The enabled principal `identity` names through `binding`. An identity
    /// that names none is `None`; only an interrupted read is a denial.
    pub fn principal<Schema: ApplicationSchema>(
        &self,
        application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        identity: &WorthQueryExternalPrincipalIdentity,
        binding: &str,
        layout: &WorthQueryPrimaryPrincipalBindingLayout,
    ) -> Result<Option<EntityId>, WorthQueryPrincipalResolutionDenial> {
        let Ok(expected_identity) = WorthQueryExternalPrincipalIdentityBinding::encode(identity)
        else {
            return Ok(None);
        };
        let Some(view) = self
            .relational
            .read_truth()
            .project_snapshot_in_request(self.snapshot, self.execution)
            .map_err(|cause| {
                entity_lookup_resolution_denial(
                    BoundedEntityFieldLookupDenialKind::Execution(cause),
                    binding,
                )
            })?
        else {
            return Ok(None);
        };
        let resolution = WorthQueryPrincipalSnapshotResolution {
            binding,
            layout,
            expected_identity: &expected_identity,
            mode: WorthQueryPrincipalResolutionMode::Ordinary,
            runtime_authority: application.execution().authority_identity(),
            binding_identity: application.installed_schema().binding_identity(),
        };
        let resolved = match self.resolve(&view, &resolution) {
            Err(Stop::Index(BoundedEntityFieldLookupDenialKind::ExactGenerationUnavailable)) => {
                self.admit_identity_index(layout, binding)?;
                self.resolve(&view, &resolution)
            }
            other => other,
        };
        match resolved {
            Ok(entity) => Ok(entity),
            Err(Stop::Index(kind)) => Err(entity_lookup_resolution_denial(kind, binding)),
            Err(Stop::Semantic(kind @ WorthQueryPrincipalResolutionDenialKind::Stopped(_))) => {
                Err(resolution_denial(kind, binding))
            }
            Err(Stop::Semantic(WorthQueryPrincipalResolutionDenialKind::Refused(_))) => Ok(None),
        }
    }

    fn resolve(
        &self,
        view: &worth_relational::facade::runtime::VisibilityProjectionView,
        resolution: &WorthQueryPrincipalSnapshotResolution<'_>,
    ) -> Result<Option<EntityId>, Stop> {
        let lookup = admitted_lookup::PrincipalLookup {
            layout: resolution.layout,
            expected_identity: resolution.expected_identity,
            mode: resolution.mode,
        };
        let checked =
            admitted_lookup::resolve_unique_mapping_candidate(view, &lookup, |lookup, parity| {
                self.relational
                    .index_access()
                    .execute_bounded_entity_field_lookup(lookup, parity, self.execution)
            })?;
        let mapping = admitted_observations::observe_mapping(self.execution, &checked)?;
        if !mapping.enabled {
            return Ok(None);
        }
        let target = admitted_observations::observe_target(
            self.execution,
            view,
            mapping.entity_id,
            resolution.layout,
        )?;
        Ok(Some(target.target))
    }

    fn admit_identity_index(
        &self,
        layout: &WorthQueryPrimaryPrincipalBindingLayout,
        binding: &str,
    ) -> Result<(), WorthQueryPrincipalResolutionDenial> {
        ensure_selected_field_indexes_admitted(
            self.execution,
            self.relational,
            self.basis,
            &[layout.index_id],
        )
        .map_err(|stop| match stop {
            SelectedFieldIndexAdmissionStop::Admission(stop) => {
                principal_admission_denial(stop, binding)
            }
            SelectedFieldIndexAdmissionStop::Native => resolution_denial(
                WorthQueryPrincipalResolutionDenialKind::Refused(
                    PrincipalRefusal::IdentityIndexUnavailable,
                ),
                binding,
            ),
        })
    }
}

impl<Schema: ApplicationSchema>
    crate::domain_computation::primary_graph::WorthQuerySelectedProductOperation<'_, Schema>
{
    /// Before anything resolves: a confined principal acts only inside its
    /// environment, and only where that environment allows impersonation.
    pub(super) fn require_principal_environment(
        &self,
        external: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        binding: &str,
    ) -> Result<(), WorthQueryPrincipalResolutionDenial> {
        let Some(confinement) = external.confinement() else {
            return Ok(());
        };
        let snapshot = self.request_basis().application_basis().snapshot_handle();
        let environment = self
            .application()
            .product_runtime
            .environment_of_relational(&snapshot.branch_id().0);
        match environment {
            Some(environment)
                if environment.domain() == confinement
                    && environment.principals() == ForkPrincipalPolicy::ImpersonateInSandbox =>
            {
                Ok(())
            }
            _ => Err(resolution_denial(
                WorthQueryPrincipalResolutionDenialKind::Refused(
                    PrincipalRefusal::ConfinedPrincipal,
                ),
                binding,
            )),
        }
    }

    /// After a principal resolves on a fork's branch: live production must
    /// still know the same principal, and every forker.
    pub(super) fn require_principal_ceiling(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        relational: &RelationalRuntime,
        external: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        (binding, layout): (&str, &WorthQueryPrimaryPrincipalBindingLayout),
        resolved: EntityId,
    ) -> Result<(), WorthQueryPrincipalResolutionDenial> {
        let refused = || {
            resolution_denial(
                WorthQueryPrincipalResolutionDenialKind::Refused(
                    PrincipalRefusal::OutsideForkCeiling,
                ),
                binding,
            )
        };
        let application = self.application();
        let snapshot = self.request_basis().application_basis().snapshot_handle();
        let Some(ceiling) = application
            .fork_ceiling(relational, snapshot, binding)
            .map_err(|_| refused())?
        else {
            return Ok(());
        };
        let production = ceiling.production_identities(execution);
        if production.principal(application, external.identity(), binding, layout)?
            != Some(resolved)
        {
            return Err(refused());
        }
        for forker in ceiling.environment().forkers() {
            production
                .principal_of_kind(application, forker, layout.principal_kind)?
                .ok_or_else(refused)?;
        }
        Ok(())
    }
}
