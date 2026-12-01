use std::collections::{BTreeMap, BTreeSet};

use worth_store_physical_format::{
    CurrentPhysicalRecordPlacement, DurableFreeSpaceManifestHeader, DurablePhysicalRootManifest,
    FreeSpaceKey, RecordFreeSpaceManifestEntry,
};
use worth_store_recovery_physics::{
    PhysicalRedoTarget, PhysicalRedoTargetIdentity, RecoveryPageObservation,
};

use super::PageObservationFailure;
use crate::progression::RecoverySelectedSourceInventory;

mod chain_successor;
mod inline_allocation;
#[cfg(test)]
mod tests;

use inline_allocation::admit_inline_allocations;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct AdmittedAbsentTargets {
    pub(super) observations: Vec<RecoveryPageObservation>,
    pub(super) inline_truth: Option<InlineAllocationTruth>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::orchestration::planning) struct InlineAllocationTruth {
    pub(in crate::orchestration::planning) next_segment: u64,
    pub(in crate::orchestration::planning) page_capacity: u32,
}

pub(super) fn admit_absent_targets(
    root: &DurablePhysicalRootManifest,
    placements: &[CurrentPhysicalRecordPlacement],
    targets: Vec<&PhysicalRedoTarget>,
    selected_source: &RecoverySelectedSourceInventory,
    absence_identity: [u8; 32],
    admitted_redo: &worth_store_recovery_physics::AdmittedPhysicalRedoMembers,
) -> Result<AdmittedAbsentTargets, PageObservationFailure> {
    for target in &targets {
        if !admitted_redo.contains_exact_observation_target(target) {
            return Err(PageObservationFailure::InvalidTarget(target.identity()));
        }
    }
    if targets.is_empty() {
        return Ok(AdmittedAbsentTargets {
            observations: Vec::new(),
            inline_truth: None,
        });
    }
    // A WAL-first chain's later members allocated from roots that were
    // committed in memory over the selected one; they are fresh above it.
    let (leading, successors): (Vec<_>, Vec<_>) = targets.iter().copied().partition(|target| {
        admitted_redo.target_source_root_generation(target) == Some(root.generation())
    });
    admit_inline_allocations(
        root,
        placements,
        &leading,
        &selected_source.free_space,
        &selected_source.free_entries,
    )?;
    chain_successor::admit_chain_successor_targets(
        root,
        &successors,
        &selected_source.free_space,
        |target| admitted_redo.target_source_root_generation(target),
    )?;
    admit_extent_allocations(&targets, &selected_source.free_space)?;
    Ok(AdmittedAbsentTargets {
        observations: targets
            .into_iter()
            .map(|target| RecoveryPageObservation::absent(target, absence_identity))
            .collect(),
        inline_truth: Some(InlineAllocationTruth {
            next_segment: selected_source.free_space.next_segment(),
            page_capacity: selected_source.free_space.segment_page_capacity(),
        }),
    })
}

fn admit_extent_allocations(
    targets: &[&PhysicalRedoTarget],
    header: &DurableFreeSpaceManifestHeader,
) -> Result<(), PageObservationFailure> {
    let mut extents = BTreeMap::new();
    for target in targets {
        let PhysicalRedoTargetIdentity::ExtentChunk {
            extent, generation, ..
        } = target.identity()
        else {
            continue;
        };
        if generation != 1 {
            return Err(PageObservationFailure::InvalidTarget(target.identity()));
        }
        extents.entry(extent).or_insert(*target);
    }
    if let Some(extent) = first_invalid_extent(extents.keys().copied(), header.next_extent()) {
        return Err(PageObservationFailure::AbsentExtentBelowFrontier {
            target: extents
                .get(&extent)
                .expect("failed extent belongs to the admitted target set")
                .identity(),
            next_extent: header.next_extent(),
        });
    }
    Ok(())
}

fn first_invalid_extent(values: impl IntoIterator<Item = u64>, first: u64) -> Option<u64> {
    let mut prior = None;
    values.into_iter().find(|value| {
        let admissible = *value >= first && prior.is_none_or(|prior| *value > prior);
        prior = Some(*value);
        !admissible
    })
}

fn allocation_sequence_above(values: impl IntoIterator<Item = u64>, first: u64) -> bool {
    first_invalid_extent(values, first).is_none()
}

/// The tail segment's reusable pages, from its selected free-space frontier.
/// `selected_pages` counts the segment's pages a selected route still names:
/// every such page is allocated, but an allocated page may name none (an
/// anchored release emptied it, or a repack vacated it), so the routes bound
/// the frontier from below instead of fixing it.
fn reusable_capacity(
    entry: RecordFreeSpaceManifestEntry,
    selected_generation: u64,
    selected_pages: u64,
    capacity: u32,
) -> Option<u64> {
    let frontier = entry.inline_free_frontier()?;
    (entry.generation() == selected_generation
        && frontier.first_unallocated() > selected_pages
        && frontier
            .first_unallocated()
            .checked_add(frontier.unallocated_count())
            == Some(u64::from(capacity) + 1))
    .then_some(frontier.unallocated_count())
}
