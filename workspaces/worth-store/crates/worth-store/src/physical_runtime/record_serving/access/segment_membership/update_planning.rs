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

/// Per page key: the entry to set, or `None` to remove the page.
type Updates = BTreeMap<SegmentPageKey, Option<RecordSegmentPageManifestEntry>>;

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
    if removals.iter().any(|key| updates.contains_key(key)) {
        return Err(ManifestLookupFailure::Damaged);
    }
    let updates = &updates
        .iter()
        .map(|(key, entry)| (*key, Some(*entry)))
        .chain(removals.iter().map(|key| (*key, None)))
        .collect::<Updates>();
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
            planner.write_leaves(updates.values().flatten().copied().collect())?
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
        updates: &Updates,
    ) -> Result<Vec<SegmentManifestBlockReference>, ManifestLookupFailure> {
        match self
            .reader
            .read_block(self.allocation, reference, &mut self.discovery)?
        {
            PhysicalSegmentMembershipBlock::Leaf { entries, .. } => {
                let merged = merge_leaf(entries, updates)?;
                self.write_leaves(merged.into_values().collect())
            }
            PhysicalSegmentMembershipBlock::Branch { children, .. } => {
                let assigned = self.assign_updates(&children, updates);
                let mut rewritten = Vec::new();
                for (child, child_updates) in children.into_iter().zip(assigned) {
                    rewritten.extend(self.rewrite_all(child, &child_updates)?);
                }
                self.write_branch_level(rewritten)
            }
        }
    }

    fn rewrite(
        &mut self,
        reference: SegmentManifestBlockReference,
        updates: &Updates,
    ) -> Result<Vec<SegmentManifestBlockReference>, ManifestLookupFailure> {
        match self
            .reader
            .read_block(self.allocation, reference, &mut self.discovery)?
        {
            PhysicalSegmentMembershipBlock::Leaf { entries, .. } => {
                let merged = merge_leaf(entries, updates)?;
                self.write_leaves(merged.into_values().collect())
            }
            PhysicalSegmentMembershipBlock::Branch { children, .. } => {
                self.rewrite_children(children, updates)
            }
        }
    }

    fn rewrite_children(
        &mut self,
        children: Vec<SegmentManifestBlockReference>,
        updates: &Updates,
    ) -> Result<Vec<SegmentManifestBlockReference>, ManifestLookupFailure> {
        let assigned = self.assign_updates(&children, updates);
        let mut rewritten = Vec::new();
        for (child, child_updates) in children.into_iter().zip(assigned) {
            if child_updates.is_empty() {
                rewritten.push(child);
            } else {
                rewritten.extend(self.rewrite(child, &child_updates)?);
            }
        }
        self.write_branch_level(rewritten)
    }

    fn assign_updates(
        &mut self,
        children: &[SegmentManifestBlockReference],
        updates: &Updates,
    ) -> Vec<Updates> {
        let mut assigned = vec![BTreeMap::new(); children.len()];
        for (key, entry) in updates {
            let (index, comparisons) =
                crate::physical_runtime::record_serving::access::counted_search::partition_point(
                    children,
                    |child| child.last() < *key,
                );
            self.discovery.observe_comparisons(comparisons);
            let index = index.min(children.len().saturating_sub(1));
            assigned[index].insert(*key, *entry);
        }
        assigned
    }

    fn write_leaves(
        &mut self,
        entries: Vec<RecordSegmentPageManifestEntry>,
    ) -> Result<Vec<SegmentManifestBlockReference>, ManifestLookupFailure> {
        let capacity = usize::from(self.successor_capacity);
        entries
            .chunks(capacity)
            .map(|chunk| {
                let block_id = self.allocate_block()?;
                let block = PhysicalSegmentMembershipBlock::leaf(
                    self.current.tree_identity(),
                    self.successor_generation,
                    block_id,
                    chunk.to_vec(),
                    self.successor_capacity,
                )
                .ok_or(ManifestLookupFailure::Damaged)?;
                Ok(self.stage(block))
            })
            .collect()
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

/// A leaf's entries with `updates` applied. A removal must name a page the
/// leaf holds: removing an absent page is damage, never a no-op.
fn merge_leaf(
    entries: Vec<RecordSegmentPageManifestEntry>,
    updates: &Updates,
) -> Result<BTreeMap<SegmentPageKey, RecordSegmentPageManifestEntry>, ManifestLookupFailure> {
    let mut merged = entries
        .into_iter()
        .map(|entry| (SegmentPageKey::from(entry), entry))
        .collect::<BTreeMap<_, _>>();
    for (key, update) in updates {
        match update {
            Some(entry) => {
                merged.insert(*key, *entry);
            }
            None => {
                merged.remove(key).ok_or(ManifestLookupFailure::Damaged)?;
            }
        }
    }
    Ok(merged)
}
