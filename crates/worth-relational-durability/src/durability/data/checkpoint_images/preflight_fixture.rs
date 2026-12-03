//! Recovery state at the cache readmission boundary.
use super::*;
use crate::durability::data::{NativeCheckpointSectionBytes, RelationalNativeCheckpoint};
use worth_relational_contracts::internal_port::{
    branch::transition::sequence::RelationalBranchTransitionSequence,
    lineage::data::artifacts::checkpoint_artifact::LineageCheckpointDigestBasis,
    publication::patch::data::patch_position::PatchStreamPosition,
    storage::data::storage_unavailable::RelationalStorageUnavailableCause as Cause,
};
use worth_relational_storage::internal_port::durability::medium::{
    cold_source::{RelationalDurableColdSource, RelationalDurableMemberLocator},
    member_custody::RelationalDurableMemberCustody,
};

pub(super) fn cached_checkpoint(
    transitions: RelationalBranchTransitionSequence,
) -> DurableCheckpoint {
    DurableCheckpoint {
        recorded_components: Default::default(),
        retained_empty_components: vec![],
        root_kind_images: Default::default(),
        mirror_kind_images: Default::default(),
        coverage: CheckpointCoverage {
            up_to_commit: None,
            up_to_version: None,
            up_to_branch_transition: transitions,
        },
        directory: None,
        canonical_directory: None,
        commit_descriptors: Default::default(),
        mirror_schema_digest: None,
        branch_cells: vec![],
        branch_lifecycle: vec![],
        retired_branch_names: vec![],
        retired_forks: vec![],
        branch_roots: vec![],
        branch_root_schema_images: vec![],
        record_identity: Default::default(),
        record_generation_high_water: vec![],
        reusable_record_slots: vec![],
        record_slot_frontiers: vec![],
        envelopes: vec![],
        partition_images: vec![],
        aspect_contracts: vec![],
        lineage: LineageCheckpointArtifact::new(
            LineageCheckpointDigestBasis::new(0, vec![], 0, 0),
            vec![],
        ),
        index_generation_frontier: 1,
        index_definition_frontier: 1,
        index_definitions: vec![],
        derived_index_artifacts: Default::default(),
        derived_index_checkpoint: None,
        derived_index_checkpoint_format: 0,
        symbol_table: Default::default(),
        symbol_identity_frontier: 0,
        runtime_name: "preflight".into(),
    }
}

#[derive(Debug)]
pub(super) struct NoColdReads;

impl RelationalDurableColdSource for NoColdReads {
    fn retain_members(
        &self,
        _: &[RelationalDurableMemberLocator],
    ) -> Result<RelationalDurableMemberCustody, Cause> {
        panic!("checkpoint framing requires no member custody")
    }

    fn read_member(&self, _: RelationalDurableMemberLocator, _: u64) -> Result<Vec<u8>, Cause> {
        panic!("checkpoint framing requires no member reads")
    }

    fn read_commit(&self, _: PatchStreamPosition, _: u64) -> Result<Vec<u8>, Cause> {
        panic!("checkpoint framing requires no commit reads")
    }
}

pub(super) fn empty_root_roster() -> worth_execution::ExecutionImmutableBytes {
    #[derive(Default, serde::Serialize)]
    struct RootRoster {
        regions: Vec<()>,
        roots: Vec<()>,
        empty: Vec<()>,
        schemas: Vec<()>,
    }
    let bytes = rmp_serde::to_vec_named(&RootRoster::default())
        .unwrap()
        .into_boxed_slice();
    worth_execution::ExecutionImmutableBytes::from_external_bytes(std::sync::Arc::new(bytes))
}

pub(super) fn native_bytes(
    bytes: worth_execution::ExecutionImmutableBytes,
    covered: PatchStreamPosition,
    transitions: RelationalBranchTransitionSequence,
) -> RelationalNativeCheckpoint {
    let len = bytes.len();
    RelationalNativeCheckpoint::from_captured_bytes(
        bytes,
        NativeCheckpointSectionBytes {
            total: len,
            envelopes: 0,
            branch_roots: 0,
            branch_cells: 0,
            partition_mirror: 0,
            derived_indexes: 0,
            framing_and_metadata: len,
        },
        covered,
        transitions,
    )
}

pub(super) fn birth(
    schema_carrier: [u8; 32],
) -> crate::durability::source_initial_inputs::image::InitialInputEntry {
    use crate::durability::source_initial_inputs::{
        image::InitialInputEntry, recorded::RecordedEmptySchemaObservation,
    };
    use worth_relational_branch::internal_port::branch::lifecycle::RelationalBranchLifecyclePosture;
    use worth_relational_contracts::internal_port::branch::version::RelationalBranchVersion;
    InitialInputEntry::Birth(RecordedEmptySchemaObservation {
        generation: worth_foundational::FoundationalBranchReferenceGeneration::initial(),
        truth_version: RelationalBranchVersion::initial(),
        lifecycle: RelationalBranchLifecyclePosture::Live,
        schema_carrier,
    })
}
