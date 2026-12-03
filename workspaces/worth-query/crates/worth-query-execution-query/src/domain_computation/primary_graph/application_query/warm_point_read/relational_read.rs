//! Single-entry `RelationalRuntime` read for warm standing point reads:
//! checks branch-head security currentness (O(1) version equality when
//! unchanged, else fresh principal proof validation), then reads the single
//! live target entity directly from the admitted basis's resident head
//! partition via `VisibilityReadContext::execute_standing_point_read`.
use std::sync::Arc;
use worth_foundational::facade::AspectValue;
use worth_query_execution_lineage::facade::primary_graph::validate_freshness_fields_at_snapshot;
use worth_relational::facade::{
    branch::{AdmittedRelationalBranchBasis, RelationalBranchBasisDescriptor},
    identity::{EntityId, VersionId},
    indexes::DerivedIndexGenerationId,
    runtime::RelationalRuntime,
    snapshots::{SnapshotHandle, SnapshotId},
};
use worth_runtime_world::facade::ProductBranchObservation;

use super::deferred::SmallFieldRevisions;
use super::StandingPointReadEntry;
use crate::basis::WorthQueryProductBranchReadIdentity;
use crate::domain_computation::primary_graph::{
    application_query::{
        projection::WorthQueryApplicationProjectedField,
        read_execution::tree_materialization::field_presence,
    },
    exact_basis_access::open_exact_basis_snapshot,
};

fn release_query_snapshot(runtime: &RelationalRuntime, snapshot: &SnapshotHandle) {
    runtime
        .snapshots()
        .release_snapshot(snapshot)
        .expect("Query releases each owned snapshot exactly once through its issuing runtime");
}

pub(super) struct WarmRelationalReadOutput {
    pub runtime_instance_id: u64,
    pub entity_id: EntityId,
    pub snapshot_id: SnapshotId,
    pub basis_version: VersionId,
    pub basis_descriptor: Arc<RelationalBranchBasisDescriptor>,
    pub product_selection: Arc<WorthQueryProductBranchReadIdentity>,
    pub lookup_generation: DerivedIndexGenerationId,
    pub lookup_examined: usize,
    pub encoded_scope: AspectValue,
    pub projected_fields: Vec<WorthQueryApplicationProjectedField>,
    pub field_revisions: SmallFieldRevisions,
    pub advance_security_version: Option<(VersionId, u64)>,
}

pub(super) enum WarmRelationalStep {
    Hit(WarmRelationalReadOutput),
    EvictAndFallback,
    Fallback,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn execute_single_entry_relational_read(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    relational: &RelationalRuntime,
    security_rel_basis: &AdmittedRelationalBranchBasis,
    data_observation: &ProductBranchObservation,
    data_rel_basis: &AdmittedRelationalBranchBasis,
    is_pinned: bool,
    entry: &StandingPointReadEntry,
    encoded_scope: AspectValue,
) -> WarmRelationalStep {
    let security_version = security_rel_basis.observation().version_id();
    let data_ref_gen = data_observation.reference_generation().get();
    let advance_security_version = if security_version != entry.facts.last_verified_security_version
    {
        let Ok(security_snapshot) = open_exact_basis_snapshot(relational, security_rel_basis)
        else {
            return WarmRelationalStep::Fallback;
        };
        let verified = validate_freshness_fields_at_snapshot(
            execution,
            relational,
            &security_snapshot,
            entry.facts.mapping_entity_id,
            entry.facts.target_relation_id,
            entry.facts.principal_entity_id,
            entry.facts.principal_binding_name.as_ref(),
            &entry.facts.freshness,
            &entry.facts.principal_layout,
            &entry.facts.expected_external_identity,
        );
        release_query_snapshot(relational, &security_snapshot);
        if verified.is_err() {
            return WarmRelationalStep::EvictAndFallback;
        }
        Some((security_version, data_ref_gen))
    } else {
        None
    };

    let Some(read_outcome) = relational.read_truth().execute_standing_point_read(
        execution,
        data_rel_basis,
        entry.plan.scope_equality_index_id,
        entry.plan.scope_entity_kind,
        &entry.plan.scope_field_layout.locator,
        &encoded_scope,
        |record| {
            let mut projected = Vec::with_capacity(entry.plan.projection_fields.len());
            let mut revisions =
                SmallFieldRevisions::with_capacity(entry.plan.projection_fields.len());
            for field in entry.plan.projection_fields.iter() {
                let revision =
                    record.observed_field_revision(field.aspect_key(), field.field_key());
                let value = field_presence::value(
                    Some(record.observe_aspect_field(field.aspect_key(), field.field_key())),
                    field.presence(),
                    field.result_path(),
                )
                .ok()?;
                if let Some(value) = value {
                    if value.value_family() != field.scalar_family()
                        || matches!(value, AspectValue::ContentRef(_))
                    {
                        return None;
                    }
                    projected.push(WorthQueryApplicationProjectedField::new(
                        field,
                        value.clone(),
                    ));
                }
                revisions.push(revision);
            }
            Some((projected, revisions))
        },
    ) else {
        return WarmRelationalStep::Fallback;
    };

    let (projected_fields, field_revisions) = read_outcome.value;
    let reuse_cached_basis = !is_pinned
        && data_ref_gen == entry.facts.cached_reference_generation
        && read_outcome.version_id == entry.facts.last_verified_security_version;
    let (basis_descriptor, product_selection) = if reuse_cached_basis {
        (
            Arc::clone(&entry.facts.cached_basis_descriptor),
            Arc::clone(&entry.facts.cached_product_selection),
        )
    } else {
        (
            Arc::new(data_rel_basis.descriptor().clone()),
            Arc::new(WorthQueryProductBranchReadIdentity::from_observation(
                data_observation,
            )),
        )
    };
    WarmRelationalStep::Hit(WarmRelationalReadOutput {
        runtime_instance_id: data_rel_basis.identity().runtime_instance_id(),
        entity_id: read_outcome.entity_id,
        snapshot_id: read_outcome.snapshot_id,
        basis_version: read_outcome.version_id,
        basis_descriptor,
        product_selection,
        lookup_generation: read_outcome.generation_id,
        lookup_examined: 1,
        encoded_scope,
        projected_fields,
        field_revisions,
        advance_security_version,
    })
}
