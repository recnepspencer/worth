// The parity driver is compiled exclusively by this source court. The recorded
// source paths keep the existing caller and runtime-root registrations.
#[path = "../../../indexes/access/execution.rs"]
mod index_parity_execution;
#[path = "../../../indexes/access/routing.rs"]
mod index_parity_routing;
#[path = "../../../indexes/access/scratch.rs"]
pub(crate) mod index_parity_scratch;
#[path = "../../../indexes/access/query_index_parity.rs"]
mod index_query_parity;
#[path = "../../../indexes/access/pinning/resident_index_inspection.rs"]
mod resident_index_inspection;

mod admitted_entity_field_lookup;
mod bounded_entity_field_lookup;
mod bounded_relation_join_lookup;
mod candidate_index_publication;
mod canonical_build_basis;
mod discard_rebuild;
mod entity_field_pages;
mod entity_field_selection_cardinality;
mod fork_observation_currency;
mod generation_selection_locality;
mod historical_relation_field_lookup;
mod maintenance;
mod maintenance_admission;
mod maintenance_kind_routing;
mod maintenance_lifecycle;
mod maintenance_locality;
mod maintenance_slot_reuse;
mod prepared_entity_field_lookup;
mod recovery_and_execution_models;
mod related_entity_ordered_lookup;
mod related_entity_prefix;
mod related_entity_schema_recovery;
mod relation_field_lookup;
mod request_owned_build;
mod request_paid_maintenance;

use crate::facade::history::BranchId;
use crate::facade::indexes::{
    DerivedIndexBuildRequest, DerivedIndexDefinition, DerivedIndexId, DerivedIndexKind,
};
use crate::facade::query::{IndexParityMode, QueryAccessContract, QueryAccessPath};
use crate::tests::support::*;
use std::sync::Arc;

fn runtime_with_index_field_aspects() -> RelationalRuntime {
    runtime_with_declared_aspect_schema(CascadeDeletePolicy::CascadeDeleteRelations)
}

fn certification_index_runtime() -> RelationalRuntime {
    runtime_with_declared_aspect_schema_profile(
        RelationalRuntimeProfile::CertificationCore,
        CascadeDeletePolicy::CascadeDeleteRelations,
    )
}

// CONTRACT: derived_index
// LANES: success, access_contract, determinism
mod patch_allocation;

mod bulk_commit_allocation;

mod cold_memory_boundary;

mod read_charge_pins;

use candidate_index_publication::reconstruct_installed_at_head;
