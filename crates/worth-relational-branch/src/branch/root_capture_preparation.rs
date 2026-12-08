use std::sync::Arc;

use crate::history::data::CanonicalCommitEnvelope;
use crate::storage::overlay::PartitionAccess;
use crate::storage::RelationalPublishedPartitionDelta;

use super::{
    axes, capture, PreparedRelationalBranchRootCapture, RelationalBranchRoot,
    RelationalBranchRootAxes, RelationalBranchRootCaptureDenial,
    RelationalBranchRootIdentityIssuer, RelationalBranchRootPublicationCost,
    RelationalBranchRootSchemaAuthority, RelationalBranchVisibilityCommitment,
    RelationalCommittedBranchRoot, RelationalPersistentRegionSet, RelationalRootCorrectnessIndex,
};

struct PreparedRootRegions {
    regions: Arc<RelationalPersistentRegionSet>,
    entity_slot_count: usize,
    relation_slot_count: usize,
    storage_root: [u8; 32],
    content_accumulator: [u8; 32],
    publication_cost: RelationalBranchRootPublicationCost,
}

struct PreparedRootSchema {
    authority: Arc<RelationalBranchRootSchemaAuthority>,
    schema_root: [u8; 32],
    allocation: PreparedSchemaAllocation,
}

enum PreparedSchemaAllocation {
    Reused,
    New { authoritative_bytes: u64 },
}

pub(super) fn prepare(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    issuer: &RelationalBranchRootIdentityIssuer,
    partitions: &impl PartitionAccess,
    published_delta: &RelationalPublishedPartitionDelta<'_>,
    previous: Option<&Arc<RelationalBranchRoot>>,
    previous_residency: &crate::storage::residency::OperationResidency,
    envelope: Arc<CanonicalCommitEnvelope>,
    content: &crate::content::publication::ContentPublication,
    registry: &crate::schema::data::RelationalSchemaRegistry,
    symbols: &crate::runtime::state::subsystems::services::symbol_table::RuntimeSymbolTable,
    planned_schema: Option<&Arc<crate::branch::root::RelationalBranchRootSchemaAuthority>>,
) -> Result<PreparedRelationalBranchRootCapture, RelationalBranchRootCaptureDenial> {
    crate::execution::phase_observation::run(
        execution,
        "root_admission",
        || {
            if content.records() != envelope.content.records() {
                return Err(RelationalBranchRootCaptureDenial::UnadmittedContent);
            }
            let memory = super::reserve_arc_memory::<RelationalBranchRoot>(Some(execution))?;
            let root_id = issuer.issue_root_id()?;
            let prepared_schema = prepare_schema(
                issuer,
                previous,
                &envelope.schema_authority,
                envelope.descriptor_semantics_version,
                registry,
                planned_schema,
            )?;
            let change = crate::branch::commit_change::build_commit_change(
                execution,
                previous.map(Arc::as_ref),
                previous_residency,
                published_delta,
                Arc::clone(&envelope),
                previous.is_none_or(|root| {
                    root.schema_authority().authority_digest() != prepared_schema.schema_root
                }),
            )?;
            let prepared_regions = prepare_regions(
                execution,
                issuer,
                root_id,
                partitions,
                published_delta,
                previous,
                previous_residency,
                symbols,
                &prepared_schema.authority,
                &change,
            )?;
            let publication_cost = prepared_schema.apply_cost(prepared_regions.publication_cost)?;
            let correctness_index = RelationalRootCorrectnessIndex::AuthoritativeFallback;
            let evidence = super::RelationalRootCommitEvidence::original_for_request(
                execution,
                Arc::clone(&envelope),
            )?;
            let original = evidence
                .original_payload()
                .expect("Original preparation carries mandatory payload custody");
            let axes = RelationalBranchRootAxes {
                storage_version: envelope.commit.version_id.0,
                storage_root: prepared_regions.storage_root,
                schema_root: prepared_schema.schema_root,
                correctness_index,
                visibility: RelationalBranchVisibilityCommitment::for_payload_for_request(
                    original.payload(),
                    prepared_regions.storage_root,
                    prepared_schema.schema_root,
                    correctness_index,
                    execution,
                )?,
            };
            let root = Arc::new(RelationalBranchRoot {
                publication_bases: Default::default(),
                content: content.directory()?,
                managed_source_image: Default::default(),
                id: root_id,
                regions: prepared_regions.regions,
                entity_slot_count: prepared_regions.entity_slot_count,
                relation_slot_count: prepared_regions.relation_slot_count,
                content_accumulator: prepared_regions.content_accumulator,
                output_publication_positions: if envelope.is_unmerged_output_publication_step() {
                    previous
                        .map(|root| root.output_publication_positions.clone())
                        .unwrap_or_default()
                } else {
                    // The recovery class refuses merged physical output ownership.
                    // Carry no old selector across an unsupported canonical step.
                    crate::history::data::RequiredOutputPublicationPositions::unresolved_at(
                        envelope.commit.commit_id,
                    )
                },
                execution_contracts: if planned_schema.is_none() {
                    previous
                        .map(|source| source.execution_contracts.clone())
                        .unwrap_or_default()
                } else {
                    Default::default()
                },
                schema_authority: prepared_schema.authority,
                _memory: memory,
                committed: Some(RelationalCommittedBranchRoot {
                    commit_change: Some(change),
                    descriptor: super::RelationalBranchRootDescriptor::new(
                        axes.storage_root,
                        axes.schema_root,
                    ),
                    evidence,
                    axes,
                    publication_cost,
                }),
            });
            Ok(PreparedRelationalBranchRootCapture { root })
        },
        RelationalBranchRootCaptureDenial::Execution,
    )
}

#[allow(clippy::too_many_arguments)]
fn prepare_regions(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    issuer: &RelationalBranchRootIdentityIssuer,
    root_id: u64,
    partitions: &impl PartitionAccess,
    published_delta: &RelationalPublishedPartitionDelta<'_>,
    previous: Option<&Arc<RelationalBranchRoot>>,
    previous_residency: &crate::storage::residency::OperationResidency,
    symbols: &crate::runtime::state::subsystems::services::symbol_table::RuntimeSymbolTable,
    schema: &Arc<RelationalBranchRootSchemaAuthority>,
    change: &Arc<crate::branch::maintenance::CommitChange>,
) -> Result<PreparedRootRegions, RelationalBranchRootCaptureDenial> {
    let (regions, publication_cost) = match previous {
        Some(previous) if previous.committed.is_some() => capture::build_incremental_regions(
            execution,
            issuer,
            root_id,
            published_delta,
            &previous.read_within(previous_residency),
            symbols,
            schema,
            Some(change),
        )?,
        _ => crate::storage::substrate::maintenance::ReconstructionLane::enter_reconstruction(
            |lane| {
                let projected = published_delta.projected_partitions_from_access(lane, partitions);
                capture::build_initial_regions(
                    lane,
                    execution,
                    issuer,
                    root_id,
                    &projected,
                    &symbols.interner_snapshot(),
                )
            },
        )?,
    };
    let (entity_slot_count, relation_slot_count) =
        root_slot_counts(&regions, previous, published_delta);
    let (storage_root, content_accumulator) = axes::storage_root_for(&regions);
    Ok(PreparedRootRegions {
        regions,
        entity_slot_count,
        relation_slot_count,
        storage_root,
        content_accumulator,
        publication_cost,
    })
}

pub(super) fn root_slot_counts(
    regions: &RelationalPersistentRegionSet,
    previous: Option<&Arc<RelationalBranchRoot>>,
    published_delta: &RelationalPublishedPartitionDelta<'_>,
) -> (usize, usize) {
    let Some(previous) = previous.filter(|root| root.committed.is_some()) else {
        return regions
            .values()
            .fold((0, 0), |(entities, relations), region| {
                (
                    entities.saturating_add(region.entity_slots),
                    relations.saturating_add(region.relation_slots),
                )
            });
    };
    published_delta.partition_ids().fold(
        (previous.entity_slot_count, previous.relation_slot_count),
        |(entities, relations), partition_id| {
            let old = previous.regions.get(partition_id);
            let new = regions.get(partition_id);
            (
                entities
                    .saturating_sub(old.map_or(0, |region| region.entity_slots))
                    .saturating_add(new.map_or(0, |region| region.entity_slots)),
                relations
                    .saturating_sub(old.map_or(0, |region| region.relation_slots))
                    .saturating_add(new.map_or(0, |region| region.relation_slots)),
            )
        },
    )
}

fn prepare_schema(
    issuer: &RelationalBranchRootIdentityIssuer,
    previous: Option<&Arc<RelationalBranchRoot>>,
    expected: &crate::schema::data::SchemaAuthoritySnapshot,
    semantics: crate::schema::data::DescriptorSemanticsVersion,
    registry: &crate::schema::data::RelationalSchemaRegistry,
    planned_authority: Option<&Arc<RelationalBranchRootSchemaAuthority>>,
) -> Result<PreparedRootSchema, RelationalBranchRootCaptureDenial> {
    let schema_root = crate::schema::data::schema_authority_snapshot_digest_bytes(expected);
    if let Some(authority) = planned_authority.filter(|authority| {
        authority.matches(expected) && authority.descriptor_semantics_version() == semantics
    }) {
        let authority = Arc::clone(authority);
        let reused =
            previous.is_some_and(|source| Arc::ptr_eq(&source.schema_authority, &authority));
        return Ok(PreparedRootSchema {
            allocation: if reused {
                PreparedSchemaAllocation::Reused
            } else {
                PreparedSchemaAllocation::New {
                    authoritative_bytes: authority.authoritative_allocation_bytes(),
                }
            },
            authority,
            schema_root,
        });
    }
    if let Some(previous) = previous.filter(|root| {
        root.schema_authority.matches(expected)
            && root.schema_authority.descriptor_semantics_version() == semantics
    }) {
        return Ok(PreparedRootSchema {
            authority: Arc::clone(&previous.schema_authority),
            schema_root,
            allocation: PreparedSchemaAllocation::Reused,
        });
    }
    let allocation_id = issuer.issue_schema_authority_id()?;
    let authority = RelationalBranchRootSchemaAuthority::capture(
        allocation_id,
        registry,
        expected,
        semantics,
        previous.map(|root| root.schema_authority.as_ref()),
    )
    .ok_or(RelationalBranchRootCaptureDenial::SchemaRootMismatch {
        descriptor_root: schema_root,
        canonical_root: registry.authority_digest_bytes(),
    })?;
    Ok(PreparedRootSchema {
        allocation: PreparedSchemaAllocation::New {
            authoritative_bytes: authority.authoritative_allocation_bytes(),
        },
        authority,
        schema_root,
    })
}

impl PreparedRootSchema {
    fn apply_cost(
        &self,
        mut cost: RelationalBranchRootPublicationCost,
    ) -> Result<RelationalBranchRootPublicationCost, RelationalBranchRootCaptureDenial> {
        match self.allocation {
            PreparedSchemaAllocation::Reused => cost.reused_schema_authorities = 1,
            PreparedSchemaAllocation::New {
                authoritative_bytes,
            } => {
                cost.new_schema_authorities = 1;
                cost.new_authoritative_bytes = cost
                    .new_authoritative_bytes
                    .checked_add(authoritative_bytes)
                    .ok_or(
                        RelationalBranchRootCaptureDenial::AllocationAccountingOverflow(
                            crate::identity::data::PartitionId::main(),
                        ),
                    )?;
            }
        }
        Ok(cost)
    }
}

#[cfg(test)]
#[path = "root_capture_preparation/schema_reuse_tests.rs"]
mod schema_reuse_tests;
