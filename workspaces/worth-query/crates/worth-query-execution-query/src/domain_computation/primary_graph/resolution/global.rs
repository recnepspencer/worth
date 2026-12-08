//! Global principal resolution uses the same enabled mapping and target checks.
use super::{
    admitted::{resolve_mapping_and_target, AdmittedPrincipalResolutionStop},
    admitted_lookup::PrincipalLookup,
    WorthQueryPrimaryPrincipalBindingLayout, WorthQueryPrincipalFreshnessEvidence,
    WorthQueryPrincipalResolutionMode,
};
use std::{collections::BTreeMap, sync::Weak};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::AspectValue;
use worth_query_declaration::facade::authentication::{
    WorthQueryExternalPrincipalIdentity, WorthQueryExternalPrincipalIdentityBinding,
};
use worth_query_installation::facade::ApplicationScalarValueBinding;
use worth_relational::facade::identity::{EntityId, KindId};
use worth_runtime_world::facade::{
    ExpectedSubstrateRev, GlobalRelationalRead, GlobalRelationalWorld, SubstrateSeq,
};

/// The Home's global identity source and its installed principal layouts.
pub struct GlobalPrincipalSource {
    pub(super) world: Weak<GlobalRelationalWorld>,
    pub(super) bindings: BTreeMap<String, WorthQueryPrimaryPrincipalBindingLayout>,
}

impl GlobalPrincipalSource {
    pub(crate) fn belongs_to(&self, world: &std::sync::Arc<GlobalRelationalWorld>) -> bool {
        self.world.ptr_eq(&std::sync::Arc::downgrade(world))
    }

    pub fn new(
        world: Weak<GlobalRelationalWorld>,
        bindings: BTreeMap<String, WorthQueryPrimaryPrincipalBindingLayout>,
    ) -> Self {
        Self { world, bindings }
    }

    pub(super) fn resolve_current(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        binding: &str,
        identity: &WorthQueryExternalPrincipalIdentity,
        mode: WorthQueryPrincipalResolutionMode,
    ) -> Result<
        (ResolvedGlobalPrincipal, ExpectedSubstrateRev),
        super::WorthQueryPrincipalResolutionDenial,
    > {
        use super::{
            entity_lookup_resolution_denial, resolution_denial, PrincipalRefusal,
            WorthQueryPrincipalResolutionDenialKind,
        };
        let denied = |reason| {
            resolution_denial(
                WorthQueryPrincipalResolutionDenialKind::Refused(reason),
                binding,
            )
        };
        let layout = self
            .bindings
            .get(binding)
            .ok_or_else(|| denied(PrincipalRefusal::BindingNotInstalled))?;
        let world = self
            .world
            .upgrade()
            .ok_or_else(|| denied(PrincipalRefusal::StalePrincipalProof))?;
        let current = world
            .snapshot()
            .map_err(|_| denied(PrincipalRefusal::StalePrincipalProof))?;
        current.ensure_field_index(
            layout.index_id,
            crate::domain_computation::primary_graph::index_maintenance_budget::ordinary_index_maintenance_budget(),
            execution,
        ).map_err(|_| denied(PrincipalRefusal::IdentityIndexUnavailable))?;
        let expected = WorthQueryExternalPrincipalIdentityBinding::encode(identity)
            .map_err(|_| denied(PrincipalRefusal::StalePrincipalProof))?;
        let principal = resolve_global_principal(execution, &current, layout, &expected, mode)
            .map_err(|stop| match stop {
                AdmittedPrincipalResolutionStop::Index(kind) => {
                    entity_lookup_resolution_denial(kind, binding)
                }
                AdmittedPrincipalResolutionStop::Semantic(kind) => resolution_denial(kind, binding),
            })?;
        Ok((principal, current.rev()))
    }
}

/// Principal identity resolved on one exact application-wide revision.
pub struct ResolvedGlobalPrincipal {
    pub entity: EntityId,
    pub identity: AspectValue,
    pub sequence: SubstrateSeq,
    pub(super) mapping: EntityId,
    pub(super) relation: worth_relational::facade::identity::RelationId,
    pub(super) freshness: WorthQueryPrincipalFreshnessEvidence,
    pub(super) examined: usize,
}

/// A registry account selected on an exact global root for administrative
/// inspection. This value deliberately carries no authentication authority.
pub struct GlobalRegistryAccount {
    pub mapping: EntityId,
    pub principal: EntityId,
}

pub fn resolve_global_principal(
    request: &ExecutionRequest<'_, '_>,
    source: &GlobalRelationalRead<'_>,
    layout: &WorthQueryPrimaryPrincipalBindingLayout,
    expected_identity: &AspectValue,
    mode: WorthQueryPrincipalResolutionMode,
) -> Result<ResolvedGlobalPrincipal, AdmittedPrincipalResolutionStop> {
    let (mapping, target, examined) = resolve_mapping_and_target(
        request,
        source.visibility(),
        PrincipalLookup {
            layout,
            expected_identity,
            mode,
        },
        |lookup, parity| source.lookup_field(lookup, parity, request),
    )?;
    Ok(ResolvedGlobalPrincipal {
        entity: target.target,
        identity: target.principal_identity.clone(),
        sequence: source.rev().sequence(),
        mapping: mapping.entity_id,
        relation: target.relation_id,
        freshness: WorthQueryPrincipalFreshnessEvidence::new(mapping, target),
        examined,
    })
}

pub fn lookup_global_registry_account(
    request: &ExecutionRequest<'_, '_>,
    source: &GlobalRelationalRead<'_>,
    layout: &WorthQueryPrimaryPrincipalBindingLayout,
    expected_identity: &AspectValue,
) -> Result<GlobalRegistryAccount, AdmittedPrincipalResolutionStop> {
    let lookup = PrincipalLookup {
        layout,
        expected_identity,
        mode: WorthQueryPrincipalResolutionMode::Ordinary,
    };
    let view = source.visibility();
    let checked = super::admitted_lookup::resolve_unique_mapping_candidate(
        view,
        &lookup,
        |lookup, parity| source.lookup_field(lookup, parity, request),
    )?;
    let account = super::admitted_observations::observe_mapping(request, &checked)?;
    let target =
        super::admitted_observations::observe_target(request, view, account.entity_id, layout)?;
    Ok(GlobalRegistryAccount {
        mapping: account.entity_id,
        principal: target.target,
    })
}

pub fn lookup_global_registry_directory(
    request: &ExecutionRequest<'_, '_>,
    source: &GlobalRelationalRead<'_>,
    principal: EntityId,
    membership: KindId,
) -> Result<EntityId, AdmittedPrincipalResolutionStop> {
    super::admitted_observations::observe_single_target(
        request,
        source.visibility(),
        principal,
        membership,
    )
    .map_err(Into::into)
}
