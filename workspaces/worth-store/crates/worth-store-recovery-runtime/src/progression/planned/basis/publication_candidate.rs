use worth_store_physical_format::{
    DurablePhysicalRootManifest, DurableRootSelector, PhysicalRecordFormatDeclaration,
    RecordArtifactFile,
};

use super::{PlanningMemoryDenial, PlanningResidentAllowance};
use super::{
    RecoveryBaseImagePlan, RecoveryObservedSuccessorCandidate,
    RecoveryPublicationCandidateArtifact, RecoverySelectedSourceInventory,
};
use crate::entry::PhysicalRecoverySuccessorCandidateDenial;
use canonical_successor::CanonicalCandidate;

mod adoption;
mod canonical_successor;
mod cost;
pub(super) mod encoding;
mod frame_storage;
mod frontier;
mod historical_result;
mod inventory;
#[cfg(test)]
mod own_successor_tests;
mod protocol;
mod release_head;
mod topology_transcript;

pub(crate) use historical_result::verified_historical_release_transition;

pub(super) struct RecoveryCandidateBasis {
    pub(super) root: DurablePhysicalRootManifest,
    pub(super) referenced_artifacts: Box<[RecordArtifactFile]>,
    pub(super) artifacts: Box<[RecoveryPublicationCandidateArtifact]>,
    pub(super) materialization_cost: CandidateMaterializationCost,
    pub(super) staged_current_selector: DurableRootSelector,
    pub(super) release_topology: Option<super::RecoveryReleaseTopologyProof>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct CandidateMaterializationCost {
    comparison_scratch_bytes: u64,
    publication_bytes: u64,
}

impl CandidateMaterializationCost {
    pub(crate) const fn comparison_scratch_bytes(self) -> u64 {
        self.comparison_scratch_bytes
    }

    pub(crate) const fn publication_bytes(self) -> u64 {
        self.publication_bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum CandidateBuildDenial {
    Memory(PlanningMemoryDenial),
    StagingBytes { observed: u64 },
    SuccessorCandidate(PhysicalRecoverySuccessorCandidateDenial),
    Invalid,
}

impl From<PlanningMemoryDenial> for CandidateBuildDenial {
    fn from(denial: PlanningMemoryDenial) -> Self {
        Self::Memory(denial)
    }
}

pub(super) fn build(
    store: worth_store_physical_format::store_namespace::StableStoreIdentity,
    base: &RecoveryBaseImagePlan,
    source: &RecoverySelectedSourceInventory,
    source_routes: &[worth_store_physical_format::CurrentPhysicalRecordPlacement],
    observed_successor: Option<RecoveryObservedSuccessorCandidate>,
    format: PhysicalRecordFormatDeclaration,
    publication: u64,
    maintenance: bool,
    verified_drops: &[worth_store_physical_format::PersistedRecordIdentity],
    maximum_manifest_entries: u64,
    maximum_staging_bytes: u64,
    allowance: &mut PlanningResidentAllowance,
) -> Result<RecoveryCandidateBasis, CandidateBuildDenial> {
    let generation = base.destination_generation();
    let selected = base.selected_root();
    let final_inventory = inventory::finalize(
        source,
        base.actions(),
        base.segment_updates(),
        base.root_states(),
        (
            selected.last_inline_record(),
            selected.last_inline_segment(),
        ),
        selected.node_capacity(),
        generation,
        maximum_staging_bytes / 40,
        allowance,
    )?;
    let mut comparison_scratch_bytes = 0;
    let (root, mut build, referenced_artifacts) = match observed_successor {
        Some(observed) => {
            adoption::admit_observed(base, source, &final_inventory, &observed, allowance)?;
            let used_before_derivation = allowance.used();
            let matched = CanonicalCandidate::observed(format, generation, &observed.artifacts)
                .and_then(|matcher| {
                    canonical_successor::derive(
                        base,
                        source,
                        &final_inventory,
                        matcher,
                        maintenance || observed.root.requires_maintenance_protocol(),
                        allowance,
                    )
                })
                .and_then(|(expected_root, matcher)| Ok((expected_root, matcher.finish_match()?)));
            let (expected_root, scratch_bytes) = match matched {
                Ok(matched) => matched,
                Err(denial) => {
                    allowance.release_to_baseline(used_before_derivation);
                    return Err(denial);
                }
            };
            debug_assert_eq!(expected_root, observed.root);
            comparison_scratch_bytes = scratch_bytes;
            observed_build(observed, allowance)?
        }
        None => {
            let (root, build) = build_new(
                base,
                source,
                &final_inventory,
                format,
                maintenance,
                allowance,
            )?;
            let referenced_artifacts = topology_artifacts(&build.artifacts, build.allowance)?;
            (root, build, referenced_artifacts)
        }
    };
    let staged_current_selector = protocol::push_candidates(
        &mut build,
        store,
        format,
        base.selected_selector(),
        generation,
        publication,
    )?;
    build
        .artifacts
        .sort_unstable_by_key(|artifact| artifact.artifact);
    let publication_bytes =
        cost::candidate_materialization_bytes(&root, &referenced_artifacts, &build.artifacts)?;
    let release_topology = if !verified_drops.is_empty() {
        let (topology, scratch) = topology_transcript::mint(
            base,
            base.selected_root(),
            source,
            source_routes,
            &root,
            &build.artifacts,
            &final_inventory,
            format,
            verified_drops,
            maximum_manifest_entries,
            maximum_staging_bytes,
            build.allowance,
        )?;
        comparison_scratch_bytes = comparison_scratch_bytes.max(scratch);
        Some(topology)
    } else {
        None
    };
    final_inventory.release(build.allowance)?;
    let artifacts = build.allowance.charge_boxed_slice(build.artifacts)?;
    Ok(RecoveryCandidateBasis {
        root,
        referenced_artifacts,
        artifacts,
        materialization_cost: CandidateMaterializationCost {
            comparison_scratch_bytes,
            publication_bytes,
        },
        staged_current_selector,
        release_topology,
    })
}

fn observed_build<'a>(
    observed: RecoveryObservedSuccessorCandidate,
    allowance: &'a mut PlanningResidentAllowance,
) -> Result<
    (
        DurablePhysicalRootManifest,
        CandidateBuild<'a>,
        Box<[RecordArtifactFile]>,
    ),
    CandidateBuildDenial,
> {
    let mut build = CandidateBuild {
        artifacts: allowance.reserve(
            observed
                .artifacts
                .len()
                .checked_add(3)
                .ok_or(CandidateBuildDenial::Invalid)?,
        )?,
        allowance,
    };
    let RecoveryObservedSuccessorCandidate {
        root,
        referenced_artifacts,
        artifacts,
        placements,
        segment_entries,
        free_entries,
        free_space: _,
    } = observed;
    let discarded_bytes = PlanningResidentAllowance::slot_bytes::<
        worth_store_physical_format::CurrentPhysicalRecordPlacement,
    >(placements.len())?
    .checked_add(PlanningResidentAllowance::slot_bytes::<
        worth_store_physical_format::RecordSegmentPageManifestEntry,
    >(segment_entries.len())?)
    .and_then(|bytes| {
        bytes.checked_add(
            PlanningResidentAllowance::slot_bytes::<
                worth_store_physical_format::RecordFreeSpaceManifestEntry,
            >(free_entries.len())
            .ok()?,
        )
    })
    .ok_or(CandidateBuildDenial::Invalid)?;
    drop((placements, segment_entries, free_entries));
    build.allowance.release(discarded_bytes);
    let descriptor_bytes = PlanningResidentAllowance::slot_bytes::<
        super::RecoveryObservedCandidateArtifact,
    >(artifacts.len())?;
    for artifact in artifacts.into_vec() {
        build.push_owned(artifact.artifact, artifact.bytes)?;
    }
    build.allowance.release(descriptor_bytes);
    Ok((root, build, referenced_artifacts))
}

fn topology_artifacts(
    artifacts: &[RecoveryPublicationCandidateArtifact],
    allowance: &mut PlanningResidentAllowance,
) -> Result<Box<[RecordArtifactFile]>, CandidateBuildDenial> {
    let mut topology = allowance.reserve(artifacts.len())?;
    topology.extend(
        artifacts
            .iter()
            .map(RecoveryPublicationCandidateArtifact::artifact)
            .filter(|artifact| {
                matches!(
                    artifact,
                    RecordArtifactFile::RootManifest { .. }
                        | RecordArtifactFile::RootRoutingBlock { .. }
                        | RecordArtifactFile::ReleaseCustodyHeadBlock { .. }
                        | RecordArtifactFile::SegmentMembershipBlock { .. }
                        | RecordArtifactFile::FreeSpaceManifest { .. }
                        | RecordArtifactFile::FreeSpaceMembershipBlock { .. }
                )
            }),
    );
    topology.sort_unstable();
    Ok(allowance.charge_boxed_slice(topology)?)
}

/// Recovery's own successor: the canonical successor, kept for publication.
fn build_new<'a>(
    base: &RecoveryBaseImagePlan,
    source: &RecoverySelectedSourceInventory,
    final_inventory: &inventory::FinalInventory,
    format: PhysicalRecordFormatDeclaration,
    maintenance: bool,
    allowance: &'a mut PlanningResidentAllowance,
) -> Result<(DurablePhysicalRootManifest, CandidateBuild<'a>), CandidateBuildDenial> {
    let (root, emitted) = canonical_successor::derive(
        base,
        source,
        final_inventory,
        CanonicalCandidate::emitted(format, base.destination_generation()),
        maintenance,
        allowance,
    )?;
    let emitted = emitted.into_emitted()?;
    let emitted_bytes = PlanningResidentAllowance::vector_bytes(&emitted)?;
    let mut build = CandidateBuild {
        artifacts: allowance.reserve(emitted.len())?,
        allowance,
    };
    for (artifact, bytes) in emitted {
        build.push_owned(artifact, bytes)?;
    }
    build.allowance.release(emitted_bytes);
    Ok((root, build))
}

pub(super) struct CandidateBuild<'a> {
    artifacts: Vec<RecoveryPublicationCandidateArtifact>,
    allowance: &'a mut PlanningResidentAllowance,
}
