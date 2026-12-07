//! The canonical successor root: what the writer's copy-on-write planner
//! makes from the selected root and the replayed inventory. Each tree keeps
//! every block its updates do not reach, path-copies the rest, and keeps the
//! selected segment root when membership did not change. Recovery derives its
//! own successor this way and adopts a dead writer's candidate only when it is
//! this derivation, byte for byte.
use worth_store_physical_format::{
    durable_frame_seal, DurablePhysicalRootManifest, RecordArtifactFile,
};

use super::{inventory, CandidateBuildDenial};
use crate::progression::planned::basis::{RecoveryBaseImagePlan, RecoverySelectedSourceInventory};
use crate::progression::planned::PlanningResidentAllowance;

mod canonical_candidate;
mod free_space;
mod root_routing;
mod segment_membership;

pub(super) use canonical_candidate::CanonicalCandidate;

/// Produces every artifact of the canonical successor into `matcher` and
/// returns its root with the target. `maintenance` marks the root with the
/// maintenance protocol, as does a selected root that requires it.
pub(super) fn derive<'observed>(
    base: &RecoveryBaseImagePlan,
    source: &RecoverySelectedSourceInventory,
    final_inventory: &inventory::FinalInventory,
    mut matcher: CanonicalCandidate<'observed>,
    maintenance: bool,
    allowance: &mut PlanningResidentAllowance,
) -> Result<(DurablePhysicalRootManifest, CanonicalCandidate<'observed>), CandidateBuildDenial> {
    let generation = base.destination_generation();
    let selected = base.selected_root();
    let format = matcher.format;
    let (segment_root, next_segment_block) =
        segment_membership::derive(&mut matcher, base, source, final_inventory, allowance)?;
    let free = free_space::derive(&mut matcher, base, source, final_inventory, allowance)?;
    let free_bytes = super::encoding::free_header(&free, format, allowance)?;
    let free_checksum =
        durable_frame_seal(&free_bytes).expect("an encoded block is a sealed frame");
    matcher.produce(
        RecordArtifactFile::FreeSpaceManifest { generation },
        free_bytes,
        allowance,
    )?;
    let (routing_root, next_block) =
        root_routing::derive(&mut matcher, base, final_inventory, allowance)?;
    if let Some(replay) = base.release_head_replay() {
        for write in replay.effect().node_writes() {
            let reference = write.reference();
            let mut expected = allowance.reserve::<u8>(write.frame().len())?;
            expected.extend_from_slice(write.frame());
            matcher.produce(
                RecordArtifactFile::ReleaseCustodyHeadBlock {
                    generation: reference.generation(),
                    block: reference.block(),
                },
                expected,
                allowance,
            )?;
        }
    }
    let root = DurablePhysicalRootManifest::builder(
        generation,
        selected.tree_identity(),
        final_inventory.capacity,
        free_checksum,
    )
    .record_count(final_inventory.placements.len() as u64)
    .next_block(next_block)
    .next_segment_block(next_segment_block)
    .routing_root(routing_root)
    .segment_root(segment_root)
    .free_space_root(free.root())
    .release_custody_head_root(super::release_head::result_fields(base).0)
    .next_release_custody_head_block(super::release_head::result_fields(base).1)
    .tier_epoch_anchor(base.tier_epoch_anchor())
    .record_anchors(base.record_anchors())
    .latest_blob_publication(base.latest_blob_publication())
    .latest_blob_quarantine(base.latest_blob_quarantine())
    .derived_family_directory(base.derived_family_directory())
    .last_inline_record(final_inventory.last_inline_record)
    .last_inline_segment(final_inventory.last_inline_segment)
    .admit()
    .ok_or(CandidateBuildDenial::Invalid)?;
    let root = if maintenance || selected.requires_maintenance_protocol() {
        root.with_maintenance_protocol()
    } else {
        root
    };
    let root_bytes = super::encoding::root_manifest(&root, format, allowance)?;
    matcher.produce(
        RecordArtifactFile::RootManifest { generation },
        root_bytes,
        allowance,
    )?;
    Ok((root, matcher))
}
