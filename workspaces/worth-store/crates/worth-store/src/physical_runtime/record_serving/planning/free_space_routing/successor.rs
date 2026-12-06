use std::collections::BTreeMap;

use worth_store_physical_format::{
    sealed_frame_artifact_checksum, DurableFreeSpaceManifestHeader, FreeSpaceBlockReference,
    FreeSpaceKey, PhysicalFreeSpaceMembershipBlock, RecordArtifactFile,
    RecordFreeSpaceManifestEntry,
};

use super::super::super::access::manifest_routing::{
    ManifestDiscoveryCounterSnapshot, ManifestLookupFailure,
};
use super::super::super::RecordAppendError;
use super::super::super::{AdmittedPhysicalRecordFormat, AdmittedRecordAccessPolicy};
use super::super::inline_plan_failure::manifest_lookup_failure;
use super::reader::FreeSpaceReader;
mod repack;
mod update_runs;
pub(in crate::physical_runtime::record_serving) use repack::free_space_repack_bytes;
use update_runs::{assign_updates, merge_leaf, sorted_updates, KeyedUpdate, MergedLeaf};

#[cfg(test)]
#[path = "successor/tests.rs"]
mod tests;

// The planner's only read dependency. Production keeps the same admitted
// FreeSpaceReader path; the geometry tests supply canonical native blocks.
trait FreeSpaceBlockSource {
    fn read_block(
        &self,
        reference: FreeSpaceBlockReference,
        discovery: &mut ManifestDiscoveryCounterSnapshot,
    ) -> Result<PhysicalFreeSpaceMembershipBlock, ManifestLookupFailure>;
}

struct AdmittedFreeSpaceBlockSource<'a, 'media> {
    allocation: &'a worth_store_buffer_pool::OperationAllocationGrant,
    reader: &'a FreeSpaceReader<'media>,
}

impl FreeSpaceBlockSource for AdmittedFreeSpaceBlockSource<'_, '_> {
    fn read_block(
        &self,
        reference: FreeSpaceBlockReference,
        discovery: &mut ManifestDiscoveryCounterSnapshot,
    ) -> Result<PhysicalFreeSpaceMembershipBlock, ManifestLookupFailure> {
        self.reader
            .read_block(self.allocation, reference, discovery)
    }
}

#[derive(Clone, Copy)]
pub(in crate::physical_runtime::record_serving) enum FreeSpaceUpdate {
    Available(RecordFreeSpaceManifestEntry),
    Exhausted,
}

pub(in crate::physical_runtime::record_serving) struct FreeSpacePublicationPlan {
    pub(in crate::physical_runtime::record_serving) header: DurableFreeSpaceManifestHeader,
    pub(in crate::physical_runtime::record_serving) blocks: Vec<(RecordArtifactFile, Vec<u8>)>,
    pub(in crate::physical_runtime::record_serving) discovery: ManifestDiscoveryCounterSnapshot,
}

pub(in crate::physical_runtime::record_serving) struct FreeSpaceSuccessorRequest {
    pub(in crate::physical_runtime::record_serving) generation: u64,
    pub(in crate::physical_runtime::record_serving) node_capacity: u16,
    pub(in crate::physical_runtime::record_serving) segment_page_capacity: u32,
    pub(in crate::physical_runtime::record_serving) next_segment: u64,
    pub(in crate::physical_runtime::record_serving) next_page: u64,
    pub(in crate::physical_runtime::record_serving) next_extent: u64,
    pub(in crate::physical_runtime::record_serving) next_arena: u64,
    pub(in crate::physical_runtime::record_serving) updates:
        BTreeMap<FreeSpaceKey, FreeSpaceUpdate>,
}

impl FreeSpaceSuccessorRequest {
    fn segment_page_capacity(&self) -> u32 {
        self.segment_page_capacity
    }
}

pub(in crate::physical_runtime::record_serving) fn plan_free_space_successor(
    allocation: &worth_store_buffer_pool::OperationAllocationGrant,
    residency: super::super::super::residency::PhysicalResidencyWorkPort,
    format: AdmittedPhysicalRecordFormat,
    access: AdmittedRecordAccessPolicy,
    current: &DurableFreeSpaceManifestHeader,
    request: FreeSpaceSuccessorRequest,
) -> Result<FreeSpacePublicationPlan, RecordAppendError> {
    let reader = FreeSpaceReader::serving(residency, format, access, current);
    let source = AdmittedFreeSpaceBlockSource {
        allocation,
        reader: &reader,
    };
    plan_with_source(&source, format, current, request, allocation.bytes())
}

fn plan_with_source<S: FreeSpaceBlockSource>(
    source: &S,
    format: AdmittedPhysicalRecordFormat,
    current: &DurableFreeSpaceManifestHeader,
    request: FreeSpaceSuccessorRequest,
    local_metadata_limit: u64,
) -> Result<FreeSpacePublicationPlan, RecordAppendError> {
    let segment_page_capacity = request.segment_page_capacity();
    if !super::super::policy_units::manifest_capacity_can_branch(request.node_capacity)
        || !super::super::policy_units::manifest_capacity_can_branch(current.node_capacity())
    {
        return Err(manifest_lookup_failure(ManifestLookupFailure::Damaged));
    }
    let mut planner = FreeSpacePlanner {
        source,
        format,
        tree_identity: current.tree_identity(),
        generation: request.generation,
        node_capacity: request.node_capacity,
        next_block: current.next_block(),
        blocks: Vec::new(),
        discovery: ManifestDiscoveryCounterSnapshot::default(),
        inserted: 0,
        removed: 0,
    };
    let updates = sorted_updates(&request.updates);
    let mut roots = match current.root() {
        Some(root) if request.node_capacity != current.node_capacity() => planner
            .rewrite_all(root, &updates)
            .map_err(manifest_lookup_failure)?,
        Some(root) => planner
            .rewrite_root(root, &updates)
            .map_err(manifest_lookup_failure)?,
        None => planner
            .write_merged_leaf(Vec::new(), &updates)
            .map_err(manifest_lookup_failure)?,
    };
    while roots.len() > 1 {
        roots = planner
            .write_branches(roots)
            .map_err(manifest_lookup_failure)?;
    }
    let entry_count = current
        .entry_count()
        .checked_add(planner.inserted)
        .and_then(|count| count.checked_sub(planner.removed))
        .ok_or(ManifestLookupFailure::Damaged)
        .map_err(manifest_lookup_failure)?;
    let required_level =
        worth_store_physical_format::required_tree_level(entry_count, request.node_capacity);
    if roots.last().map(|root| root.level()) != required_level {
        let prior_discovery = planner.discovery;
        let expected_changes = (planner.inserted, planner.removed);
        // All incremental blocks are uncommitted planning output. Drop them
        // before the source-root traversal and start from the durable frontier.
        drop(roots);
        drop(planner);
        return repack::repack(
            source,
            format,
            current,
            &request,
            prior_discovery,
            expected_changes,
            local_metadata_limit,
        );
    }
    let header = DurableFreeSpaceManifestHeader::new_with_tier_epoch(
        request.generation,
        current.tree_identity(),
        request.node_capacity,
        segment_page_capacity,
        entry_count,
        request.next_segment,
        request.next_page,
        request.next_extent,
        request.next_arena,
        current.tier_epoch_start(),
        current.arena_capacity(),
        current.arena_alignment(),
        planner.next_block,
        roots.pop(),
    )
    .ok_or(ManifestLookupFailure::Damaged)
    .map_err(manifest_lookup_failure)?;
    Ok(FreeSpacePublicationPlan {
        header,
        blocks: planner.blocks,
        discovery: planner.discovery,
    })
}

struct FreeSpacePlanner<'source, S: FreeSpaceBlockSource> {
    source: &'source S,
    format: AdmittedPhysicalRecordFormat,
    tree_identity: u64,
    generation: u64,
    node_capacity: u16,
    next_block: u64,
    blocks: Vec<(RecordArtifactFile, Vec<u8>)>,
    discovery: ManifestDiscoveryCounterSnapshot,
    inserted: u64,
    removed: u64,
}

impl<S: FreeSpaceBlockSource> FreeSpacePlanner<'_, S> {
    fn rewrite_root(
        &mut self,
        reference: FreeSpaceBlockReference,
        updates: &[KeyedUpdate],
    ) -> Result<Vec<FreeSpaceBlockReference>, ManifestLookupFailure> {
        self.rewrite_inner(reference, updates, true)
    }

    fn rewrite_all(
        &mut self,
        reference: FreeSpaceBlockReference,
        updates: &[KeyedUpdate],
    ) -> Result<Vec<FreeSpaceBlockReference>, ManifestLookupFailure> {
        match self.source.read_block(reference, &mut self.discovery)? {
            PhysicalFreeSpaceMembershipBlock::Leaf { entries, .. } => {
                self.write_merged_leaf(entries, updates)
            }
            PhysicalFreeSpaceMembershipBlock::Branch { children, .. } => {
                let assigned = assign_updates(&children, updates, &mut self.discovery)?;
                let mut rewritten = Vec::new();
                for (child, child_updates) in children.into_iter().zip(assigned) {
                    rewritten.extend(self.rewrite_all(child, child_updates)?);
                }
                self.write_branches(rewritten)
            }
        }
    }

    fn rewrite(
        &mut self,
        reference: FreeSpaceBlockReference,
        updates: &[KeyedUpdate],
    ) -> Result<Vec<FreeSpaceBlockReference>, ManifestLookupFailure> {
        self.rewrite_inner(reference, updates, false)
    }

    fn rewrite_inner(
        &mut self,
        reference: FreeSpaceBlockReference,
        updates: &[KeyedUpdate],
        at_root: bool,
    ) -> Result<Vec<FreeSpaceBlockReference>, ManifestLookupFailure> {
        match self.source.read_block(reference, &mut self.discovery)? {
            PhysicalFreeSpaceMembershipBlock::Leaf { entries, .. } => {
                self.write_merged_leaf(entries, updates)
            }
            PhysicalFreeSpaceMembershipBlock::Branch { children, .. } => {
                let assigned = assign_updates(&children, updates, &mut self.discovery)?;
                let mut rewritten = Vec::new();
                for (child, child_updates) in children.into_iter().zip(assigned) {
                    if child_updates.is_empty() {
                        rewritten.push(child);
                    } else {
                        rewritten.extend(self.rewrite(child, child_updates)?);
                    }
                }
                if at_root && rewritten.len() == 1 {
                    Ok(rewritten)
                } else {
                    self.write_branches(rewritten)
                }
            }
        }
    }

    /// Merges a leaf's entries with its run, counts the insertions and
    /// removals, and writes the merged entries.
    fn write_merged_leaf(
        &mut self,
        entries: Vec<RecordFreeSpaceManifestEntry>,
        updates: &[KeyedUpdate],
    ) -> Result<Vec<FreeSpaceBlockReference>, ManifestLookupFailure> {
        let MergedLeaf {
            entries,
            inserted,
            removed,
        } = merge_leaf(entries, updates);
        self.inserted += inserted;
        self.removed += removed;
        self.write_leaves(entries)
    }

    fn write_leaves(
        &mut self,
        entries: Vec<RecordFreeSpaceManifestEntry>,
    ) -> Result<Vec<FreeSpaceBlockReference>, ManifestLookupFailure> {
        let capacity = usize::from(self.node_capacity);
        if entries.len() <= capacity {
            // An unsplit leaf moves its entries into its block.
            return if entries.is_empty() {
                Ok(Vec::new())
            } else {
                Ok(vec![self.write_leaf(entries)?])
            };
        }
        entries
            .chunks(capacity)
            .map(|chunk| self.write_leaf(chunk.to_vec()))
            .collect()
    }

    fn write_leaf(
        &mut self,
        entries: Vec<RecordFreeSpaceManifestEntry>,
    ) -> Result<FreeSpaceBlockReference, ManifestLookupFailure> {
        let block = PhysicalFreeSpaceMembershipBlock::leaf(
            self.tree_identity,
            self.generation,
            self.allocate_block()?,
            entries,
            self.node_capacity,
        )
        .ok_or(ManifestLookupFailure::Damaged)?;
        Ok(self.stage(block))
    }

    fn write_branches(
        &mut self,
        children: Vec<FreeSpaceBlockReference>,
    ) -> Result<Vec<FreeSpaceBlockReference>, ManifestLookupFailure> {
        children
            .chunks(usize::from(self.node_capacity))
            .map(|chunk| {
                let block = PhysicalFreeSpaceMembershipBlock::branch(
                    self.tree_identity,
                    self.generation,
                    self.allocate_block()?,
                    chunk[0]
                        .level()
                        .checked_add(1)
                        .ok_or(ManifestLookupFailure::Damaged)?,
                    chunk.to_vec(),
                    self.node_capacity,
                )
                .ok_or(ManifestLookupFailure::Damaged)?;
                Ok(self.stage(block))
            })
            .collect()
    }

    fn allocate_block(&mut self) -> Result<u64, ManifestLookupFailure> {
        let block = self.next_block;
        self.next_block = block.checked_add(1).ok_or(ManifestLookupFailure::Damaged)?;
        Ok(block)
    }

    fn stage(&mut self, block: PhysicalFreeSpaceMembershipBlock) -> FreeSpaceBlockReference {
        let bytes = block.encode(self.format.declaration());
        // The block was just sealed, so the checksum of every byte follows
        // from its stored frame checksum without a second pass.
        let reference = block.reference(
            sealed_frame_artifact_checksum(&bytes)
                .expect("an encoded membership block is a sealed frame"),
        );
        self.blocks.push((
            RecordArtifactFile::FreeSpaceMembershipBlock {
                generation: self.generation,
                block: block.block(),
            },
            bytes,
        ));
        reference
    }
}
