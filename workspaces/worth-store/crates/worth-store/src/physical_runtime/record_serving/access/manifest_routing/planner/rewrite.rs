use std::collections::{BTreeMap, BTreeSet};

use worth_store_physical_format::{
    CurrentPhysicalRecordPlacement, DurablePhysicalRootManifest, ManifestBlockReference,
    PersistedRecordIdentity, PhysicalRootRoutingBlock, RecordArtifactFile,
    RootRoutingCoordinateKey,
};

use super::leaf_updates::{DropRun, UpdateRun};
use super::{
    assignment, leaf_updates, ManifestDiscoveryCounterSnapshot, ManifestLookupFailure,
    ManifestReader,
};

/// Copy-on-write routing-block rewrite for one successor root.
pub(super) struct UpdatePlanner<'reader> {
    pub(super) allocation:
        &'reader crate::physical_runtime::cache::staging::OperationAllocationGrant,
    pub(super) reader: &'reader ManifestReader<'reader>,
    pub(super) current: &'reader DurablePhysicalRootManifest,
    pub(super) successor_generation: u64,
    pub(super) successor_capacity: u16,
    pub(super) next_block: u64,
    pub(super) blocks: Vec<(RecordArtifactFile, Vec<u8>)>,
    pub(super) discovery: ManifestDiscoveryCounterSnapshot,
    pub(super) inserted: u64,
    pub(super) removed: u64,
    /// The coordinate keys each written leaf's uniqueness check sorts, one
    /// buffer for every leaf of the rewrite.
    coordinate_scratch: Vec<RootRoutingCoordinateKey>,
}

impl<'reader> UpdatePlanner<'reader> {
    pub(super) fn new(
        allocation: &'reader crate::physical_runtime::cache::staging::OperationAllocationGrant,
        reader: &'reader ManifestReader<'reader>,
        current: &'reader DurablePhysicalRootManifest,
        successor_generation: u64,
        successor_capacity: u16,
    ) -> Self {
        Self {
            allocation,
            reader,
            current,
            successor_generation,
            successor_capacity,
            next_block: current.next_block(),
            blocks: Vec::new(),
            discovery: ManifestDiscoveryCounterSnapshot::default(),
            inserted: 0,
            removed: 0,
            coordinate_scratch: Vec::new(),
        }
    }
}

impl UpdatePlanner<'_> {
    /// Rewrites the tree under `reference` with the commit's placement map
    /// and drop set, borrowed once as sorted runs that every level slices.
    pub(super) fn rewrite_root(
        &mut self,
        reference: ManifestBlockReference,
        updates: &BTreeMap<PersistedRecordIdentity, CurrentPhysicalRecordPlacement>,
        drops: &BTreeSet<PersistedRecordIdentity>,
    ) -> Result<Vec<ManifestBlockReference>, ManifestLookupFailure> {
        let updates = updates.iter().collect::<Vec<_>>();
        let drops = drops.iter().collect::<Vec<_>>();
        self.rewrite(reference, &updates, &drops)
    }

    fn rewrite(
        &mut self,
        reference: ManifestBlockReference,
        updates: &UpdateRun<'_>,
        drops: &DropRun<'_>,
    ) -> Result<Vec<ManifestBlockReference>, ManifestLookupFailure> {
        let block =
            self.reader
                .read_shared_block(self.allocation, reference, &mut self.discovery)?;
        match &*block {
            PhysicalRootRoutingBlock::Leaf { entries, .. } => {
                let merged = leaf_updates::merge_leaf(entries, updates, drops);
                self.inserted += merged.inserted;
                self.removed += merged.removed;
                self.write_leaves(merged.entries)
            }
            PhysicalRootRoutingBlock::Branch { children, .. } => {
                self.rewrite_children(children, updates, drops)
            }
        }
    }

    fn rewrite_children(
        &mut self,
        children: &[ManifestBlockReference],
        updates: &UpdateRun<'_>,
        drops: &DropRun<'_>,
    ) -> Result<Vec<ManifestBlockReference>, ManifestLookupFailure> {
        let assigned = assignment::assign_updates(children, updates, drops, &mut self.discovery)?;
        let mut rewritten = Vec::with_capacity(children.len());
        for (child, (child_updates, child_drops)) in children.iter().copied().zip(assigned) {
            if child_updates.is_empty() && child_drops.is_empty() {
                rewritten.push(child);
            } else {
                rewritten.extend(self.rewrite(child, child_updates, child_drops)?);
            }
        }
        self.write_branch_level(rewritten)
    }

    pub(super) fn write_leaves(
        &mut self,
        entries: Vec<CurrentPhysicalRecordPlacement>,
    ) -> Result<Vec<ManifestBlockReference>, ManifestLookupFailure> {
        level_blocks(entries, usize::from(self.successor_capacity))
            .into_iter()
            .map(|chunk| {
                let block_id = self.allocate_block()?;
                // The scratch only has to hold the chunk: the constructor
                // checks identity, order and coordinate uniqueness exactly as
                // `PhysicalRootRoutingBlock::leaf` does, without a fresh
                // buffer per leaf.
                self.coordinate_scratch.reserve(chunk.len());
                let block = PhysicalRootRoutingBlock::leaf_with_uniqueness_scratch(
                    self.current.tree_identity(),
                    self.successor_generation,
                    block_id,
                    chunk,
                    self.successor_capacity,
                    &mut self.coordinate_scratch,
                )
                .ok_or(ManifestLookupFailure::Damaged)?;
                Ok(self.stage(block))
            })
            .collect()
    }

    fn write_branch_level(
        &mut self,
        children: Vec<ManifestBlockReference>,
    ) -> Result<Vec<ManifestBlockReference>, ManifestLookupFailure> {
        level_blocks(children, usize::from(self.successor_capacity))
            .into_iter()
            .map(|chunk| {
                let block_id = self.allocate_block()?;
                let level = chunk[0]
                    .level()
                    .checked_add(1)
                    .ok_or(ManifestLookupFailure::Damaged)?;
                let block = PhysicalRootRoutingBlock::branch(
                    self.current.tree_identity(),
                    self.successor_generation,
                    block_id,
                    level,
                    chunk,
                    self.successor_capacity,
                )
                .ok_or(ManifestLookupFailure::Damaged)?;
                Ok(self.stage(block))
            })
            .collect()
    }

    pub(super) fn write_parent_level(
        &mut self,
        children: Vec<ManifestBlockReference>,
    ) -> Result<Vec<ManifestBlockReference>, ManifestLookupFailure> {
        if children.len() == 1 {
            Ok(children)
        } else {
            self.write_branch_level(children)
        }
    }

    fn allocate_block(&mut self) -> Result<u64, ManifestLookupFailure> {
        let block = self.next_block;
        self.next_block = self
            .next_block
            .checked_add(1)
            .ok_or(ManifestLookupFailure::Damaged)?;
        Ok(block)
    }

    fn stage(&mut self, block: PhysicalRootRoutingBlock) -> ManifestBlockReference {
        let bytes = block.encode(self.reader.format_declaration());
        // The block was just sealed, so the checksum of every byte follows
        // from its stored frame checksum without a second pass.
        let reference = block.reference(
            worth_store_physical_format::durable_frame_seal(&bytes)
                .expect("an encoded routing block is a sealed frame"),
        );
        self.blocks.push((
            RecordArtifactFile::RootRoutingBlock {
                generation: self.successor_generation,
                block: block.block(),
            },
            bytes,
        ));
        reference
    }
}

/// The blocks one level of a rewrite is written as: a level that fits one
/// block moves into it whole, and only a level that splits is copied out in
/// capacity-sized runs. An empty level writes no block.
fn level_blocks<T: Clone>(items: Vec<T>, capacity: usize) -> Vec<Vec<T>> {
    if (1..=capacity).contains(&items.len()) {
        vec![items]
    } else {
        items.chunks(capacity).map(<[T]>::to_vec).collect()
    }
}

#[cfg(test)]
mod tests;
