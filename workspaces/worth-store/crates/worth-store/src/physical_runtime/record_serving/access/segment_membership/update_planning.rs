use std::collections::{BTreeMap, BTreeSet};

use worth_store_physical_format::{
    sealed_frame_artifact_checksum, DurablePhysicalRootManifest, PhysicalSegmentMembershipBlock,
    RecordArtifactFile, RecordSegmentPageManifestEntry, SegmentManifestBlockReference,
    SegmentPageKey,
};

use super::SegmentMembershipReader;
use crate::physical_runtime::record_serving::{
    access::manifest_routing::{ManifestDiscoveryCounterSnapshot, ManifestLookupFailure},
    residency::PhysicalResidencyWorkPort,
    AdmittedPhysicalRecordFormat, AdmittedRecordAccessPolicy,
};

mod update_runs;
use update_runs::{assign_updates, merge_leaf, sorted_page_updates, PageUpdate};

pub(in crate::physical_runtime::record_serving) struct SegmentMembershipPublicationPlan {
    pub(in crate::physical_runtime::record_serving) root: Option<SegmentManifestBlockReference>,
    pub(in crate::physical_runtime::record_serving) next_block: u64,
    pub(in crate::physical_runtime::record_serving) blocks: Vec<(RecordArtifactFile, Vec<u8>)>,
    pub(in crate::physical_runtime::record_serving) discovery: ManifestDiscoveryCounterSnapshot,
}

pub(in crate::physical_runtime::record_serving) struct SegmentMembershipUpdateContext<'plan> {
    pub(in crate::physical_runtime::record_serving) allocation:
        &'plan worth_store_buffer_pool::OperationAllocationGrant,
    pub(in crate::physical_runtime::record_serving) residency: PhysicalResidencyWorkPort,
    pub(in crate::physical_runtime::record_serving) format: AdmittedPhysicalRecordFormat,
    pub(in crate::physical_runtime::record_serving) access: AdmittedRecordAccessPolicy,
    pub(in crate::physical_runtime::record_serving) current: &'plan DurablePhysicalRootManifest,
    pub(in crate::physical_runtime::record_serving) successor_generation: u64,
    pub(in crate::physical_runtime::record_serving) successor_capacity: u16,
}

pub(in crate::physical_runtime::record_serving) fn plan_segment_membership_updates(
    context: SegmentMembershipUpdateContext<'_>,
    updates: &BTreeMap<SegmentPageKey, RecordSegmentPageManifestEntry>,
    removals: &BTreeSet<SegmentPageKey>,
) -> Result<SegmentMembershipPublicationPlan, ManifestLookupFailure> {
    let updates = &sorted_page_updates(updates, removals)?;
    let SegmentMembershipUpdateContext {
        allocation,
        residency,
        format,
        access,
        current,
        successor_generation,
        successor_capacity,
    } = context;
    if !crate::physical_runtime::record_serving::planning::policy_units::
        manifest_capacity_can_branch(successor_capacity)
        || !crate::physical_runtime::record_serving::planning::policy_units::
            manifest_capacity_can_branch(current.node_capacity())
    {
        return Err(ManifestLookupFailure::Damaged);
    }
    let reader = SegmentMembershipReader::serving(residency, format, access, current.clone());
    let mut planner = SegmentMembershipUpdatePlanner {
        allocation,
        reader: &reader,
        current,
        successor_generation,
        successor_capacity,
        next_block: current.next_segment_block(),
        blocks: Vec::new(),
        discovery: ManifestDiscoveryCounterSnapshot::default(),
    };
    let mut roots = match current.segment_root() {
        Some(root) if updates.is_empty() && successor_capacity == current.node_capacity() => {
            vec![root]
        }
        Some(root) if successor_capacity != current.node_capacity() => {
            planner.rewrite_all(root, updates)?
        }
        Some(root) => planner.rewrite(root, updates)?,
        None if removals.is_empty() => {
            planner.write_leaves(updates.iter().filter_map(|(_, entry)| *entry).collect())?
        }
        None => return Err(ManifestLookupFailure::Damaged),
    };
    while roots.len() > 1 {
        roots = planner.write_branch_level(roots)?;
    }
    Ok(SegmentMembershipPublicationPlan {
        root: roots.pop(),
        next_block: planner.next_block,
        blocks: planner.blocks,
        discovery: planner.discovery,
    })
}

struct SegmentMembershipUpdatePlanner<'reader> {
    allocation: &'reader worth_store_buffer_pool::OperationAllocationGrant,
    reader: &'reader SegmentMembershipReader<'reader>,
    current: &'reader DurablePhysicalRootManifest,
    successor_generation: u64,
    successor_capacity: u16,
    next_block: u64,
    blocks: Vec<(RecordArtifactFile, Vec<u8>)>,
    discovery: ManifestDiscoveryCounterSnapshot,
}

impl SegmentMembershipUpdatePlanner<'_> {
    fn rewrite_all(
        &mut self,
        reference: SegmentManifestBlockReference,
        updates: &[PageUpdate],
    ) -> Result<Vec<SegmentManifestBlockReference>, ManifestLookupFailure> {
        match self
            .reader
            .read_block(self.allocation, reference, &mut self.discovery)?
        {
            PhysicalSegmentMembershipBlock::Leaf { entries, .. } => {
                self.write_leaves(merge_leaf(entries, updates)?)
            }
            PhysicalSegmentMembershipBlock::Branch { children, .. } => {
                let assigned = assign_updates(&children, updates, &mut self.discovery)?;
                let mut rewritten = Vec::new();
                for (child, child_updates) in children.into_iter().zip(assigned) {
                    rewritten.extend(self.rewrite_all(child, child_updates)?);
                }
                self.write_branch_level(rewritten)
            }
        }
    }

    fn rewrite(
        &mut self,
        reference: SegmentManifestBlockReference,
        updates: &[PageUpdate],
    ) -> Result<Vec<SegmentManifestBlockReference>, ManifestLookupFailure> {
        match self
            .reader
            .read_block(self.allocation, reference, &mut self.discovery)?
        {
            PhysicalSegmentMembershipBlock::Leaf { entries, .. } => {
                self.write_leaves(merge_leaf(entries, updates)?)
            }
            PhysicalSegmentMembershipBlock::Branch { children, .. } => {
                self.rewrite_children(children, updates)
            }
        }
    }

    fn rewrite_children(
        &mut self,
        children: Vec<SegmentManifestBlockReference>,
        updates: &[PageUpdate],
    ) -> Result<Vec<SegmentManifestBlockReference>, ManifestLookupFailure> {
        let assigned = assign_updates(&children, updates, &mut self.discovery)?;
        let mut rewritten = Vec::new();
        for (child, child_updates) in children.into_iter().zip(assigned) {
            if child_updates.is_empty() {
                rewritten.push(child);
            } else {
                rewritten.extend(self.rewrite(child, child_updates)?);
            }
        }
        self.write_branch_level(rewritten)
    }

    /// One leaf per `successor_capacity` entries, in order; no entries
    /// write no leaf. An unsplit leaf moves its entries into its block.
    fn write_leaves(
        &mut self,
        entries: Vec<RecordSegmentPageManifestEntry>,
    ) -> Result<Vec<SegmentManifestBlockReference>, ManifestLookupFailure> {
        let capacity = usize::from(self.successor_capacity);
        if entries.len() <= capacity {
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
        entries: Vec<RecordSegmentPageManifestEntry>,
    ) -> Result<SegmentManifestBlockReference, ManifestLookupFailure> {
        let block_id = self.allocate_block()?;
        let block = PhysicalSegmentMembershipBlock::leaf(
            self.current.tree_identity(),
            self.successor_generation,
            block_id,
            entries,
            self.successor_capacity,
        )
        .ok_or(ManifestLookupFailure::Damaged)?;
        Ok(self.stage(block))
    }

    fn write_branch_level(
        &mut self,
        children: Vec<SegmentManifestBlockReference>,
    ) -> Result<Vec<SegmentManifestBlockReference>, ManifestLookupFailure> {
        let capacity = usize::from(self.successor_capacity);
        children
            .chunks(capacity)
            .map(|chunk| {
                let block_id = self.allocate_block()?;
                let level = chunk[0]
                    .level()
                    .checked_add(1)
                    .ok_or(ManifestLookupFailure::Damaged)?;
                let block = PhysicalSegmentMembershipBlock::branch(
                    self.current.tree_identity(),
                    self.successor_generation,
                    block_id,
                    level,
                    chunk.to_vec(),
                    self.successor_capacity,
                )
                .ok_or(ManifestLookupFailure::Damaged)?;
                Ok(self.stage(block))
            })
            .collect()
    }

    fn allocate_block(&mut self) -> Result<u64, ManifestLookupFailure> {
        let block = self.next_block;
        self.next_block = self
            .next_block
            .checked_add(1)
            .ok_or(ManifestLookupFailure::Damaged)?;
        Ok(block)
    }

    fn stage(&mut self, block: PhysicalSegmentMembershipBlock) -> SegmentManifestBlockReference {
        let bytes = block.encode(self.reader.format_declaration());
        // The block was just sealed, so the checksum of every byte follows
        // from its stored frame checksum without a second pass.
        let reference = block.reference(
            sealed_frame_artifact_checksum(&bytes)
                .expect("an encoded segment-membership block is a sealed frame"),
        );
        self.blocks.push((
            RecordArtifactFile::SegmentMembershipBlock {
                generation: self.successor_generation,
                block: block.block(),
            },
            bytes,
        ));
        reference
    }
}
