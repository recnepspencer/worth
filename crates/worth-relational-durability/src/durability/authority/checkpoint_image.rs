use worth_relational_contracts::internal_port as contracts;
use crate::durability::checkpoints::aspect_state_images::CheckpointAspectContractCatalog;
use crate::durability::checkpoints::images::partition_to_image_with_contracts;
use crate::durability::data::CheckpointCoverage;
use contracts::durability::data::recovery_errors::{DurabilityError, RecoveryFailureClass};
use crate::durability::data::DurableBranchRootImage;
use crate::durability::data::DurableCheckpoint;
use contracts::lineage::data::artifacts::checkpoint_artifact::LineageCheckpointArtifact;
use worth_relational_indexes::internal_port::runtime::state::subsystems::indexing::checkpoint_inputs::OriginalCheckpointIndexes;

use super::checkpoint_capture::CapturedCheckpointBasis;

/// Resolve original index custody at the checkpoint-image reconstruction boundary.
pub(super) fn capture_frozen_indexes(
    frozen: crate::durability::derived_index_artifacts::FrozenIndexCheckpoint,
    request: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<
    OriginalCheckpointIndexes,
    contracts::durability::data::native_checkpoint_capture_denial::RelationalNativeCheckpointCaptureDenial,
>{
    use contracts::durability::data::native_checkpoint_capture_denial::{
        capture_stop, RelationalNativeCheckpointCaptureDenial as Denial,
    };
    contracts::execution::request_custody::check_request(request).map_err(Denial::Request)?;
    let (indexes, original) = frozen.into_parts();
    let original = original
        .map(|image| {
            crate::durability::derived_index_artifacts::original_capture::read(&image, request)
                .map_err(capture_stop)
        })
        .transpose()?;
    indexes.resolve_authenticated(original, request)
}

impl CapturedCheckpointBasis {
    pub fn build_checkpoint_image(
        self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<DurableCheckpoint, contracts::durability::data::recovery_stop::RelationalRecoveryStop>
    {
        let CapturedCheckpointBasis {
            recorded_components,
            retained_empty_components,
            empty_component_schemas,
            component_holds: _component_holds,
            selected_directory: _,
            symbol_pages_resident: _,
            latest_commit,
            branch_cells,
            branch_lifecycle,
            retired_branch_names,
            covered_transitions,
            branch_roots,
            record_identity,
            carried_record_identity,
            envelopes,
            journal_index: _,
            envelope_cells: _,
            lineage_basis,
            commit_descriptors,
            partitions,
            aspect_contracts,
            mirror_schema_authority,
            lineage_nodes,
            relation_lineages,
            lineage_events: _,
            lineage_naming,
            lineage_event_pages_resident: _,
            lineage_event_leases: _,
            guarded_member_sources: _,
            index_state,
            index_original: _,
            retained_indexes: _,
            index_definitions,
            derived_index_checkpoint,
            symbol_table,
            symbol_identity_frontier,
            runtime_name,
        } = self;
        let record_identity = match carried_record_identity {
            Some(base) => {
                worth_relational_storage::internal_port::runtime::state::subsystems::record_identity::RecordIdentitySubsystem::snapshot_paged_base_for_request(
                    &base,
                    execution,
                )?
            }
            None => record_identity,
        };
        // The mirror retains deleted records and MVCC cells from earlier
        // revisions. Their exact contracts belong to the selected main root;
        // the current runtime's active plans cannot reinterpret those cells.
        let (mirror_plans, mirror_contracts) = match &mirror_schema_authority {
            Some(schema) => (
                schema.aspect_plans(),
                CheckpointAspectContractCatalog::from_contracts(
                    schema.retained_aspect_contracts(),
                )?,
            ),
            None => (
                &aspect_contracts,
                CheckpointAspectContractCatalog::from_plans(&aspect_contracts)?,
            ),
        };
        let CapturedBranchRootImages {
            roots: branch_roots,
            schemas: mut branch_root_schema_images,
            kinds: root_kind_images,
        } = branch_root_images(branch_roots, execution)?;
        branch_root_schema_images.extend(empty_component_schemas);
        branch_root_schema_images.sort_by_key(|image| image.carrier_digest());
        branch_root_schema_images.dedup_by_key(|image| image.carrier_digest());
        let mirror_partitions = partitions.materialize_owned_partitions()?;
        let mirror_kind_images =
            contracts::storage::substrate::maintenance::reconstruction::ReconstructionLane::enter_reconstruction(
                |lane| {
                    worth_relational_storage::internal_port::storage::residency::checkpoint_kind_images::CheckpointRegionKindImages::capture(
                        lane,
                        execution,
                        &mirror_partitions,
                    )
                },
            )
            .map_err(|cause| {
                crate::durability::checkpoints::kind_reconstruction::stop(
                    "mirror kind capture",
                    cause,
                )
            })?;
        let mirror_schema_digest = mirror_schema_authority
            .as_ref()
            .map(crate::durability::data::DurableBranchRootSchemaImage::capture)
            .transpose()
            .map_err(|error| {
                DurabilityError::new(RecoveryFailureClass::CorruptCheckpoint, error.to_string())
            })?
            .map(|image| image.carrier_digest());
        let retired_forks = lineage_naming.map_or_else(Vec::new, |naming| {
            naming.retired_checkpoint_forks(
                branch_cells
                    .iter()
                    .map(|cell| cell.branch_id.clone())
                    .collect(),
            )
        });
        Ok(DurableCheckpoint {
            recorded_components, retained_empty_components,
            directory: None, canonical_directory:None,
            root_kind_images, mirror_kind_images,
            commit_descriptors,
            mirror_schema_digest,
            coverage: CheckpointCoverage {
                up_to_commit: latest_commit.clone(),
                up_to_version: latest_commit.map(|commit| commit.version_id),
                up_to_branch_transition: covered_transitions,
            },
            branch_cells,
            branch_lifecycle,
            retired_branch_names,
            retired_forks,
            branch_roots,
            branch_root_schema_images,
            record_identity,
            record_generation_high_water: Vec::new(),
            reusable_record_slots: Vec::new(),
            record_slot_frontiers: Vec::new(),
            envelopes,
            partition_images: mirror_partitions.into_iter()
                .map(|partition| contracts::storage::substrate::maintenance::reconstruction::ReconstructionLane::enter_reconstruction(|lane| partition_to_image_with_contracts(lane, partition, mirror_plans, &mirror_contracts)))
                .collect::<Result<Vec<_>, _>>()?,
            aspect_contracts: mirror_contracts.portable_contracts(),
            lineage: LineageCheckpointArtifact::new(lineage_basis, lineage_nodes)
                .with_relation_lineages(relation_lineages),
            index_definitions,
            index_generation_frontier: index_state.generation_frontier(),
            index_definition_frontier: index_state.definition_frontier(),
            derived_index_artifacts: worth_relational_branch::internal_port::indexes::data::DerivedIndexArtifacts::default(),
            derived_index_checkpoint: Some(derived_index_checkpoint),
            derived_index_checkpoint_format:
                crate::durability::derived_index_artifacts::DerivedIndexCheckpointArtifacts::FORMAT_VERSION,
            symbol_table,
            symbol_identity_frontier,
            runtime_name,
        })
    }
}

struct CapturedBranchRootImages {
    roots: Vec<DurableBranchRootImage>,
    schemas: Vec<crate::durability::data::DurableBranchRootSchemaImage>,
    kinds: std::collections::BTreeMap<
        contracts::history::data::coordinates::CommitId,
        worth_relational_storage::internal_port::storage::residency::checkpoint_kind_images::CheckpointRegionKindImages,
    >,
}

fn branch_root_images(
    branch_roots: Vec<worth_relational_branch::internal_port::branch::root_checkpoint::RelationalBranchRootCheckpoint>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<
    CapturedBranchRootImages,
    contracts::durability::data::recovery_stop::RelationalRecoveryStop,
> {
    let mut root_kind_images = std::collections::BTreeMap::new();
    let mut schema_images = std::collections::BTreeMap::new();
    let root_images = branch_roots
        .into_iter()
        .map(|root| {
            let schema_image = crate::durability::data::DurableBranchRootSchemaImage::capture(
                root.schema_authority(),
            )
            .map_err(|error| {
                DurabilityError::new(
                    RecoveryFailureClass::CorruptCheckpoint,
                    format!("branch-root schema image encoding failed: {error}"),
                )
            })?;
            let schema_carrier_digest = schema_image.carrier_digest();
            schema_images
                .entry(schema_carrier_digest)
                .or_insert(schema_image);
            let retained_contracts = CheckpointAspectContractCatalog::from_contracts(
                root.schema_authority().retained_aspect_contracts(),
            )?;
            let partitions = root.partitions()?;
            root_kind_images.insert(
                root.commit_id(),
                contracts::storage::substrate::maintenance::reconstruction::ReconstructionLane::enter_reconstruction(
                    |lane| {
                        worth_relational_storage::internal_port::storage::residency::checkpoint_kind_images::CheckpointRegionKindImages::capture(
                            lane,
                            execution,
                            &partitions,
                        )
                    },
                )
                .map_err(|cause| {
                    crate::durability::checkpoints::kind_reconstruction::stop(
                        "root kind capture",
                        cause,
                    )
                })?,
            );
            let partition_images = partitions
                .into_iter()
                .map(|partition| {
                    contracts::storage::substrate::maintenance::reconstruction::ReconstructionLane::enter_reconstruction(|lane| partition_to_image_with_contracts(lane,
                        partition,
                        root.schema_authority().aspect_plans(),
                        &retained_contracts,
                    ))
                })
                .collect::<Result<Vec<_>, _>>()?;
            let partition_image_digest =
                contracts::storage::substrate::maintenance::reconstruction::ReconstructionLane::enter_reconstruction(|lane| crate::durability::data::branch_root_partition_image_digest(lane, &partition_images))
                    .map_err(|error| {
                        DurabilityError::new(
                            RecoveryFailureClass::CorruptCheckpoint,
                            format!("branch-root image encoding failed: {error}"),
                        )
                    })?;
            let format_version = DurableBranchRootImage::CURRENT_FORMAT_VERSION;
            let content_records = root.content().retained_records(execution)?;
            let root_image_digest = contracts::storage::substrate::maintenance::reconstruction::ReconstructionLane::enter_reconstruction(|lane| crate::durability::data::branch_root_image_digest(lane,
                format_version,
                root.commit_id(),
                partition_image_digest,
                schema_carrier_digest,
                &content_records,
            ));
            Ok::<_, contracts::durability::data::recovery_stop::RelationalRecoveryStop>(DurableBranchRootImage {
                content_records,
                format_version,
                commit_id: root.commit_id(),
                partition_images,
                partition_image_digest,
                schema_carrier_digest,
                root_image_digest,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(CapturedBranchRootImages {
        roots: root_images,
        schemas: schema_images.into_values().collect(),
        kinds: root_kind_images,
    })
}

pub fn recompute_branch_root_image_digest_for_test(root: &mut DurableBranchRootImage) {
    root.root_image_digest =
        contracts::storage::substrate::maintenance::reconstruction::ReconstructionLane::enter_reconstruction(|lane| {
            crate::durability::data::branch_root_image_digest(
                lane,
                root.format_version,
                root.commit_id,
                root.partition_image_digest,
                root.schema_carrier_digest,
                &root.content_records,
            )
        });
}

pub fn recompute_branch_root_digests_for_test(root: &mut DurableBranchRootImage) {
    root.partition_image_digest =
        contracts::storage::substrate::maintenance::reconstruction::ReconstructionLane::enter_reconstruction(|lane| {
            crate::durability::data::branch_root_partition_image_digest(
                lane,
                &root.partition_images,
            )
            .expect("mutated production image remains canonically encodable")
        });
    recompute_branch_root_image_digest_for_test(root);
}
