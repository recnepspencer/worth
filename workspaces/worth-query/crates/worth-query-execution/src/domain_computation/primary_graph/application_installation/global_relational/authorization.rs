//! Conventional S8 policies observe the global mapping, scope and grant paths.
use super::{action::FieldOf, GlobalQueryApplication};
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
    WorthQueryApplicationOperationInstallationDenial,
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
        source.ensure_field_index(
            layout.index_id,
            crate::domain_computation::primary_graph::index_maintenance_budget::ordinary_index_maintenance_budget(),
            request,
        ).map_err(Denial::Index)?;
        let external = WorthQueryExternalPrincipalIdentityBinding::encode(principal.identity())
            .map_err(Denial::AuthorizationIdentityEncode)?;
        let mode = WorthQueryPrincipalResolutionMode::Ordinary;
        let ResolvedGlobalPrincipal {
            entity,
            identity,
            sequence,
            ..
        } = resolve_global_principal(request, source, layout, &external, mode)
            .map_err(Denial::AuthorizationPrincipal)?;
        let identity = binding
            .decode_principal_identity(&identity)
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
        let mut subjects = vec![entity];
        for forker in forkers
            .iter()
            .filter(|identity| *identity != principal.identity())
        {
            let encoded = WorthQueryExternalPrincipalIdentityBinding::encode(forker)
                .map_err(Denial::AuthorizationIdentityEncode)?;
            let forker = resolve_global_principal(request, source, layout, &encoded, mode)
                .map_err(Denial::AuthorizationPrincipal)?;
            subjects.push(forker.entity);
        }
        for requirement in requirements {
            let policy = self
                .installation
                .authorization
                .policy(requirement)
                .map_err(Box::new)
                .map_err(Denial::AuthorizationPolicy)?;
            if policy.principal_kind() != layout.principal_kind
                || policy.scope_kind() != scope.kind
                || requirement.scope_entity() != field.entity()
            {
                return Err(Denial::AuthorizationDenied);
            }
            for &subject in &subjects {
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
        }
        if principal.is_expired() {
            return Err(Denial::AuthorizationDenied);
        }
        Ok(GlobalAuthorization {
            scope,
            principal_sequence: sequence,
        })
    }
}
