use worth_foundational::facade::AspectValue;
use worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestInterruption;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_declaration::facade::authentication::WorthQueryExternalPrincipalIdentityBinding;
use worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionRefusalKind as PrincipalRefusal;
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_installation::facade::ApplicationIdentityScalarValueBinding;
use worth_query_installation::facade::ApplicationScalarValueBinding;
use worth_query_installation::facade::ApplicationSchema;
use worth_query_installation::facade::ApplicationSchemaBindingIdentity;
use worth_query_installation::facade::WorthQueryInstalledPrincipalBinding;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::indexes::BoundedEntityFieldLookupRequest;
use worth_relational::facade::indexes::BoundedIndexParityMode;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::snapshots::SnapshotHandle;

use crate::domain_computation::execution_runtime::QueryExecutionRuntimeInternalPort as _;
use crate::domain_computation::execution_runtime::WorthQueryExecutionRuntime;
use crate::domain_computation::execution_runtime::WorthQueryRuntimeAuthorityIdentity;

use super::authenticated_principal::validate_freshness_at_snapshot;
use super::authenticated_principal::WorthQueryResolvedPrincipalEvidence;
use super::freshness::WorthQueryPrincipalFreshnessEvidence;
use super::observations::principal_target_read_observation;
use super::observations::{
    observe_mapping, WorthQueryPrincipalMappingObservation, WorthQueryPrincipalTargetObservation,
};

use super::resolution_denial::entity_lookup_resolution_denial;
use super::resolution_denial::principal_binding_resolution_denial;
use super::resolution_denial::resolution_denial;
use super::root::WorthQueryPrimaryGraph;
use super::schema_layout::WorthQueryPrimaryPrincipalBindingLayout;
use super::WorthQueryAuthenticatedPrincipal;
use worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionDenial;
use worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionDenialKind;

pub use worth_query_execution_lineage::facade::primary_graph::resolution::WorthQueryPrincipalResolutionMode;

struct WorthQueryPrincipalSnapshotResolution<'a> {
    binding: &'a str,
    layout: &'a WorthQueryPrimaryPrincipalBindingLayout,
    expected_identity: &'a AspectValue,
    mode: WorthQueryPrincipalResolutionMode,
    runtime_authority: WorthQueryRuntimeAuthorityIdentity,
    binding_identity: ApplicationSchemaBindingIdentity,
}

#[path = "resolution/admitted.rs"]
mod admitted;
mod branch_subject;
mod global;
pub use admitted::AdmittedPrincipalResolutionStop;
pub use global::{
    lookup_global_registry_account, lookup_global_registry_directory, resolve_global_principal,
    GlobalPrincipalSource, GlobalRegistryAccount, ResolvedGlobalPrincipal,
};
#[path = "resolution/admitted_lookup.rs"]
mod admitted_lookup;
#[path = "resolution/admitted_observations.rs"]
mod admitted_observations;
#[path = "resolution/fork_ceiling.rs"]
pub mod fork_ceiling;
#[path = "resolution/selected_product.rs"]
pub mod selected_product;
pub use selected_product::WorthQueryCandidatePrincipalRefusal;
pub use selected_product::WorthQueryIssuedSelectedPrincipal;
#[path = "resolution/principal_read_reuse.rs"]
pub(crate) mod principal_read_reuse;

fn principal_graph_binding<'a>(
    runtime: &'a WorthQueryExecutionRuntime,
    binding: &str,
) -> Result<
    (
        &'a WorthQueryPrimaryGraph,
        &'a WorthQueryPrimaryPrincipalBindingLayout,
    ),
    WorthQueryPrincipalResolutionDenial,
> {
    let graph = principal_graph(runtime, binding)?;

    let layout = graph
        .layout_ref()
        .principal_binding(binding)
        .ok_or_else(|| {
            resolution_denial(
                WorthQueryPrincipalResolutionDenialKind::Refused(
                    PrincipalRefusal::BindingNotInstalled,
                ),
                binding,
            )
        })?;
    Ok((graph, layout))
}

fn principal_admission_denial(
    stop: worth_relational::facade::mvcc::CompanionPreflightStop,
    binding: &str,
) -> WorthQueryPrincipalResolutionDenial {
    let kind = match super::provider::relational_execution_denial::preflight_execution_cause(stop) {
        Ok(cause) => WorthQueryPrincipalResolutionDenialKind::Stopped(
            super::provider::relational_execution_denial::relational_execution_kind(cause, None),
        ),
        Err(_) => WorthQueryPrincipalResolutionDenialKind::Refused(
            PrincipalRefusal::IdentityIndexUnavailable,
        ),
    };
    resolution_denial(kind, binding)
}

#[derive(Clone)]
struct ResolvedPrincipalMapping {
    mapping: WorthQueryPrincipalMappingObservation,
    target: WorthQueryPrincipalTargetObservation,
    examined_candidate_count: usize,
}

fn resolve_at_snapshot(
    runtime: &RelationalRuntime,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    snapshot: &SnapshotHandle,
    resolution: &WorthQueryPrincipalSnapshotResolution<'_>,
) -> Result<ResolvedPrincipalMapping, WorthQueryPrincipalResolutionDenial> {
    let (mapping_id, examined_candidate_count) =
        resolve_unique_mapping_candidate(runtime, execution, snapshot, resolution)?;
    let mapping = observe_mapping(
        execution,
        runtime,
        snapshot,
        mapping_id,
        resolution.layout,
        resolution.binding,
    )?;
    validate_resolved_mapping(&mapping, resolution.expected_identity, resolution.binding)?;
    let view = runtime
        .read_truth()
        .project_snapshot_in_request(snapshot, execution)
        .map_err(|cause| {
            super::resolution_denial::relational_read_denial(cause, resolution.binding)
        })?
        .ok_or_else(|| {
            resolution_denial(
                WorthQueryPrincipalResolutionDenialKind::Refused(
                    PrincipalRefusal::StalePrincipalProof,
                ),
                resolution.binding,
            )
        })?;
    principal_target_read_observation::record();
    let target =
        admitted_observations::observe_target(execution, &view, mapping_id, resolution.layout)
            .map_err(
                |admitted_observations::AdmittedPrincipalObservationStop::Semantic(kind)| {
                    resolution_denial(kind, resolution.binding)
                },
            )?;
    Ok(ResolvedPrincipalMapping {
        mapping,
        target,
        examined_candidate_count,
    })
}

impl ResolvedPrincipalMapping {
    fn into_evidence<PrincipalIdentity>(
        self,
        resolution_snapshot: Option<SnapshotHandle>,
        binding: &str,
        runtime_authority: WorthQueryRuntimeAuthorityIdentity,
        binding_identity: &ApplicationSchemaBindingIdentity,
        decode: impl FnOnce(&AspectValue) -> Option<PrincipalIdentity>,
    ) -> Result<
        WorthQueryResolvedPrincipalEvidence<PrincipalIdentity>,
        WorthQueryPrincipalResolutionDenial,
    > {
        let Self {
            mapping,
            target,
            examined_candidate_count,
        } = self;
        let principal_identity = decode(&target.principal_identity).ok_or_else(|| {
            resolution_denial(
                WorthQueryPrincipalResolutionDenialKind::Refused(
                    PrincipalRefusal::StalePrincipalProof,
                ),
                binding,
            )
        })?;
        Ok(WorthQueryResolvedPrincipalEvidence {
            principal_entity_id: target.target,
            principal_identity,
            runtime_authority,
            binding_identity: binding_identity.clone(),
            binding: binding.to_owned(),
            mapping_entity_id: mapping.entity_id,
            target_relation_id: target.relation_id,
            freshness: WorthQueryPrincipalFreshnessEvidence::new(mapping, target),
            examined_candidate_count,
            resolution_snapshot,
            global: None,
        })
    }
}

fn resolve_unique_mapping_candidate(
    runtime: &RelationalRuntime,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    snapshot: &SnapshotHandle,
    resolution: &WorthQueryPrincipalSnapshotResolution<'_>,
) -> Result<(EntityId, usize), WorthQueryPrincipalResolutionDenial> {
    let request = BoundedEntityFieldLookupRequest::new(
        snapshot.clone(),
        resolution.layout.index_id,
        resolution.layout.mapping_kind,
        resolution.layout.identity_locator().clone(),
        resolution.expected_identity.clone(),
        2,
    )
    .map_err(|denial| entity_lookup_resolution_denial(denial.kind(), resolution.binding))?;
    let parity_mode = match resolution.mode {
        WorthQueryPrincipalResolutionMode::Ordinary => BoundedIndexParityMode::Production,
        WorthQueryPrincipalResolutionMode::Certification => BoundedIndexParityMode::Certification,
    };
    let lookup = runtime
        .index_access()
        .execute_bounded_entity_field_lookup(request, parity_mode, execution)
        .map_err(|denial| entity_lookup_resolution_denial(denial.kind(), resolution.binding))?;
    if lookup.overflowed() || lookup.candidate_entity_ids().len() > 1 {
        return Err(resolution_denial(
            WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::AmbiguousPrincipal),
            resolution.binding,
        ));
    }
    let mapping_id = *lookup.candidate_entity_ids().first().ok_or_else(|| {
        resolution_denial(
            WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::UnknownPrincipal),
            resolution.binding,
        )
    })?;
    Ok((mapping_id, lookup.examined_entry_count()))
}

fn validate_resolved_mapping(
    mapping: &super::observations::WorthQueryPrincipalMappingObservation,
    expected_identity: &AspectValue,
    binding: &str,
) -> Result<(), WorthQueryPrincipalResolutionDenial> {
    if &mapping.identity != expected_identity {
        return Err(resolution_denial(
            WorthQueryPrincipalResolutionDenialKind::Refused(
                PrincipalRefusal::CorruptIdentityIndex,
            ),
            binding,
        ));
    }
    if !mapping.enabled {
        return Err(resolution_denial(
            WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::DisabledPrincipal),
            binding,
        ));
    }
    Ok(())
}

fn validate_current_schema_binding<Schema>(
    runtime: &WorthQueryExecutionRuntime,
    graph_identity: &worth_query_installation::facade::ApplicationSchemaBindingIdentity,
    proof_identity: &worth_query_installation::facade::ApplicationSchemaBindingIdentity,
    binding: &str,
) -> Result<(), WorthQueryPrincipalResolutionDenial>
where
    Schema: ApplicationSchema,
{
    let declaration = Schema::declaration().map_err(|_| {
        resolution_denial(
            WorthQueryPrincipalResolutionDenialKind::Refused(
                PrincipalRefusal::StaleInstalledSchema,
            ),
            binding,
        )
    })?;
    let current = runtime
        .installed_packages()
        .bind_application_schema(declaration)
        .map_err(|_| {
            resolution_denial(
                WorthQueryPrincipalResolutionDenialKind::Refused(
                    PrincipalRefusal::StaleInstalledSchema,
                ),
                binding,
            )
        })?;
    if current.binding_identity() == *graph_identity
        && current.binding_identity() == *proof_identity
    {
        Ok(())
    } else {
        Err(resolution_denial(
            WorthQueryPrincipalResolutionDenialKind::Refused(
                PrincipalRefusal::StaleInstalledSchema,
            ),
            binding,
        ))
    }
}

pub(super) fn admit_resolution_request(
    scope: &WorthQueryRequestScope,
    binding: &str,
    authentication_expired: bool,
) -> Result<(), WorthQueryPrincipalResolutionDenial> {
    match scope.interruption() {
        Some(WorthQueryRequestInterruption::Cancelled) => {
            return Err(resolution_denial(
                WorthQueryPrincipalResolutionDenialKind::Stopped(Err(
                    crate::domain_computation::WorthQueryProviderSessionControlStopKind::Cancelled,
                )),
                binding,
            ));
        }
        Some(WorthQueryRequestInterruption::DeadlineExceeded) => {
            return Err(resolution_denial(
                WorthQueryPrincipalResolutionDenialKind::Stopped(Err(
                    crate::domain_computation::WorthQueryProviderSessionControlStopKind::TimedOut,
                )),
                binding,
            ));
        }
        None => {}
    }
    if authentication_expired {
        return Err(resolution_denial(
            WorthQueryPrincipalResolutionDenialKind::Refused(
                PrincipalRefusal::ExpiredAuthentication,
            ),
            binding,
        ));
    }
    Ok(())
}

pub(super) fn validate_principal_clock(
    clock: &worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock,
    principal: &worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock,
    request: &WorthQueryRequestScope,
    binding: &str,
) -> Result<(), WorthQueryPrincipalResolutionDenial> {
    if clock.same_clock(principal) && principal.same_clock(request.clock()) {
        Ok(())
    } else {
        Err(resolution_denial(
            WorthQueryPrincipalResolutionDenialKind::Refused(
                worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionRefusalKind::ForeignRuntime,
            ),
            binding,
        ))
    }
}

pub(super) fn principal_graph<'a>(
    runtime: &'a WorthQueryExecutionRuntime,
    binding: &str,
) -> Result<&'a WorthQueryPrimaryGraph, WorthQueryPrincipalResolutionDenial> {
    runtime.primary_graph().ok_or_else(|| {
        resolution_denial(
            WorthQueryPrincipalResolutionDenialKind::Refused(
                PrincipalRefusal::PrimaryGraphNotInstalled,
            ),
            binding,
        )
    })
}
