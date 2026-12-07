//! Conventional S8 policies observe the global mapping, scope and grant paths.
use super::{action::FieldOf, GlobalQueryApplication};
use crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryPrincipalBindingLayout;
use worth_execution::ExecutionRequest;
use worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal;
use worth_query_declaration::facade::{
    application_operation::{ApplicationMutationBinding, ApplicationMutationScopeResolution},
    application_schema::{
        fragment::RecordSelection, ApplicationScalarValueBinding, ApplicationSchema,
    },
    authentication::{
        WorthQueryExternalPrincipalIdentity, WorthQueryExternalPrincipalIdentityBinding,
    },
};
use worth_query_execution_attempt::facade::authorization::bridge_observation::lower_bridge_observation;
use worth_query_execution_query::facade::domain_computation::primary_graph::resolution::{
    resolve_global_principal, AdmittedPrincipalResolutionStop, ResolvedGlobalPrincipal,
    WorthQueryPrincipalResolutionMode,
};
use worth_query_installation::facade::{
    ApplicationValueDecodeDenial, ApplicationValueEncodeDenial,
    WorthQueryApplicationOperationInstallationDenial, WorthQueryInstalledAbilityRequirement,
};
use worth_relational::facade::identity::{EntityId, KindId};
use worth_runtime_world::facade::{
    GlobalAuthorizationObservationDenial, GlobalAuthorizationSubject, GlobalRelationalDenial,
    GlobalRelationalRead, SubstrateDenial, SubstrateSeq,
};

#[derive(Debug)]
pub enum GlobalQueryDenial {
    Substrate(SubstrateDenial),
    AuthorizationDenied,
    AuthorizationPolicy(Box<crate::facade::primary_graph::WorthQueryOperationAuthorizationDenial>),
    AuthorizationPrincipal(AdmittedPrincipalResolutionStop),
    AuthorizationIdentityEncode(ApplicationValueEncodeDenial),
    AuthorizationIdentityDecode(ApplicationValueDecodeDenial),
    OperationBinding(WorthQueryApplicationOperationInstallationDenial),
    Registry(super::WorthQueryPrincipalRegistryRefusal),
    RegistryLookup(AdmittedPrincipalResolutionStop),
    ForeignOperation,
    UnsupportedOperation,
    InvalidScope,
    InvalidRecord,
    Lookup(worth_relational::facade::indexes::BoundedEntityFieldLookupDenialKind),
    Index(worth_relational::facade::indexes::DerivedIndexMaintenanceDenial),
    Observation(GlobalAuthorizationObservationDenial),
    Relational(GlobalRelationalDenial),
    CommittedSnapshotRelease {
        sequence: SubstrateSeq,
        cause: worth_relational::facade::branch::RelationalCommitResultSnapshotReleaseDenial,
    },
    /// The reader may not see this cross-branch result. The refusal is the
    /// same whether or not any branch references the key.
    CrossBranchDisclosureDenied,
    /// The deleted record's key is referenced by this many live branches.
    StillReferencedByBranches(std::num::NonZeroUsize),
    /// A head move is settling against the record's key; retry.
    CrossBranchCustodyBusy,
    /// The projection must be rebuilt before it can read or vouch for a key.
    CrossBranchUnavailable,
}

impl From<GlobalRelationalDenial> for GlobalQueryDenial {
    fn from(cause: GlobalRelationalDenial) -> Self {
        match cause {
            GlobalRelationalDenial::Substrate(cause) => Self::Substrate(cause),
            cause => Self::Relational(cause),
        }
    }
}

pub(super) struct AuthorizedScope {
    pub entity: EntityId,
    pub kind: KindId,
}

pub(super) struct GlobalAuthorization {
    pub scope: AuthorizedScope,
    pub principal_sequence: SubstrateSeq,
}

impl<S: ApplicationSchema> GlobalQueryApplication<S> {
    pub(super) fn authorize<B>(
        &self,
        request: &ExecutionRequest<'_, '_>,
        source: &GlobalRelationalRead<'_>,
        selected: &GlobalRelationalRead<'_>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<S>,
        forkers: &[WorthQueryExternalPrincipalIdentity],
        scope: B::ScopeBinding,
    ) -> Result<GlobalAuthorization, GlobalQueryDenial>
    where
        B: ApplicationMutationBinding<S>,
        B::ScopeBinding: ApplicationMutationScopeResolution<S, B::PrincipalIdentity>,
    {
        use GlobalQueryDenial as Denial;
        let installed = self
            .installation
            .schema
            .installed_mutation_binding::<B>()
            .map_err(Denial::OperationBinding)?;
        let binding = installed.principal_binding();
        let layout = self
            .installation
            .layout
            .principal_binding(binding.binding())
            .ok_or(Denial::AuthorizationDenied)?;
        let resolved = self.resolve_principal(request, source, layout, principal.identity())?;
        let identity = binding
            .decode_principal_identity(&resolved.identity)
            .map_err(Denial::AuthorizationIdentityDecode)?;
        let (field, value) = scope.into_field_parts(&identity);
        if &field.expected_recipe() != installed.scope_contract().field() {
            return Err(Denial::InvalidScope);
        }
        let scope = self.lookup_scope::<FieldOf<S, B>>(request, selected, field, &value)?;
        let requirements = installed.operation().contracts().ability_requirements();
        if requirements.is_empty() {
            return Err(Denial::AuthorizationDenied);
        }
        let subjects =
            self.subjects(request, source, layout, resolved.entity, principal, forkers)?;
        for requirement in requirements {
            if requirement.scope_entity() != field.entity() {
                return Err(Denial::AuthorizationDenied);
            }
            self.require_allowed(request, source, layout, &subjects, &scope, requirement)?;
        }
        if principal.is_expired() {
            return Err(Denial::AuthorizationDenied);
        }
        Ok(GlobalAuthorization {
            scope,
            principal_sequence: resolved.sequence,
        })
    }

    /// Resolves an external identity to its global principal at `source`.
    pub(super) fn resolve_principal(
        &self,
        request: &ExecutionRequest<'_, '_>,
        source: &GlobalRelationalRead<'_>,
        layout: &WorthQueryPrimaryPrincipalBindingLayout,
        identity: &WorthQueryExternalPrincipalIdentity,
    ) -> Result<ResolvedGlobalPrincipal, GlobalQueryDenial> {
        use GlobalQueryDenial as Denial;
        source.ensure_field_index(
            layout.index_id,
            crate::domain_computation::primary_graph::index_maintenance_budget::ordinary_index_maintenance_budget(),
            request,
        ).map_err(Denial::Index)?;
        let external = WorthQueryExternalPrincipalIdentityBinding::encode(identity)
            .map_err(Denial::AuthorizationIdentityEncode)?;
        let mode = WorthQueryPrincipalResolutionMode::Ordinary;
        resolve_global_principal(request, source, layout, &external, mode)
            .map_err(Denial::AuthorizationPrincipal)
    }

    /// The principal and every other forker it acts for must each hold an
    /// ability: a fork's writes carry all of its forkers' authority.
    pub(super) fn subjects(
        &self,
        request: &ExecutionRequest<'_, '_>,
        source: &GlobalRelationalRead<'_>,
        layout: &WorthQueryPrimaryPrincipalBindingLayout,
        entity: EntityId,
        principal: &WorthQueryAuthenticatedExternalPrincipal<S>,
        forkers: &[WorthQueryExternalPrincipalIdentity],
    ) -> Result<Vec<EntityId>, GlobalQueryDenial> {
        let mut subjects = vec![entity];
        for forker in forkers
            .iter()
            .filter(|identity| *identity != principal.identity())
        {
            subjects.push(
                self.resolve_principal(request, source, layout, forker)?
                    .entity,
            );
        }
        Ok(subjects)
    }

    /// Every subject must hold `requirement`'s ability on `scope`.
    pub(super) fn require_allowed(
        &self,
        request: &ExecutionRequest<'_, '_>,
        source: &GlobalRelationalRead<'_>,
        layout: &WorthQueryPrimaryPrincipalBindingLayout,
        subjects: &[EntityId],
        scope: &AuthorizedScope,
        requirement: &WorthQueryInstalledAbilityRequirement,
    ) -> Result<(), GlobalQueryDenial> {
        use GlobalQueryDenial as Denial;
        let policy = self
            .installation
            .authorization
            .policy(requirement)
            .map_err(Box::new)
            .map_err(Denial::AuthorizationPolicy)?;
        if policy.principal_kind() != layout.principal_kind || policy.scope_kind() != scope.kind {
            return Err(Denial::AuthorizationDenied);
        }
        for &subject in subjects {
            let grants = source
                .observe_authorization(
                    request,
                    GlobalAuthorizationSubject {
                        principal: (subject, layout.principal_kind),
                        scope: (scope.entity, scope.kind),
                        paths: policy.relational_paths().to_vec(),
                    },
                )
                .map_err(Denial::Observation)?;
            let observation = lower_bridge_observation(policy, &grants, requirement.policy())
                .map_err(Box::new)
                .map_err(Denial::AuthorizationPolicy)?;
            let verdict = self
                .installation
                .authorization
                .bridge()
                .evaluate(observation)
                .map_err(|cause| {
                    Denial::AuthorizationPolicy(Box::new(
                        crate::facade::primary_graph::WorthQueryOperationAuthorizationDenial::bridge_evaluation_rejected(
                            requirement.policy(),
                            cause,
                        ),
                    ))
                })?;
            if !verdict.is_allowed() {
                return Err(Denial::AuthorizationDenied);
            }
        }
        Ok(())
    }
}
