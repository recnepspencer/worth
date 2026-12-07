use worth_store_physical_format::{
    durable_frame_seal, DurableFreeSpaceManifestHeader, FreeSpaceBlockReference, FreeSpaceKey,
    PhysicalFreeSpaceMembershipBlock, RecordArtifactFile, RecordFreeSpaceManifestEntry,
};

use super::super::{encoding, inventory, CandidateBuildDenial};
use super::CanonicalCandidate;
use crate::progression::planned::basis::{RecoveryBaseImagePlan, RecoverySelectedSourceInventory};
use crate::progression::planned::PlanningResidentAllowance;

mod repack;
mod shape;
use shape::{assign, lookup, rewritten_root_level};

type Topology = std::collections::BTreeMap<(u64, u64), PhysicalFreeSpaceMembershipBlock>;

#[derive(Clone, Copy)]
enum Change {
    Available(RecordFreeSpaceManifestEntry),
    Exhausted,
}
type Update = (FreeSpaceKey, Change);

pub(super) fn derive(
    matcher: &mut CanonicalCandidate<'_>,
    base: &RecoveryBaseImagePlan,
    source: &RecoverySelectedSourceInventory,
    final_inventory: &inventory::FinalInventory,
    allowance: &mut PlanningResidentAllowance,
) -> Result<DurableFreeSpaceManifestHeader, CandidateBuildDenial> {
    let current = &source.free_space;
    let mut selected =
        allowance.reserve::<RecordFreeSpaceManifestEntry>(source.free_entries.len())?;
    selected.extend_from_slice(&source.free_entries);
    selected.sort_unstable_by_key(|entry| FreeSpaceKey::from(*entry));
    let max_updates = source
        .free_entries
        .len()
        .checked_add(final_inventory.free.len())
        .ok_or(CandidateBuildDenial::Invalid)?;
    let mut updates = allowance.reserve::<Update>(max_updates)?;
    diff_entries(&selected, &final_inventory.free, &mut updates);
    let selected_bytes = PlanningResidentAllowance::vector_bytes(&selected)?;
    drop(selected);
    allowance.release(selected_bytes);
    let generation = base.destination_generation();
    let rewrite_all = final_inventory.capacity != current.node_capacity();
    // The publishing step keeps a path-copied tree only at the packed height
    // for its final entry count; otherwise it rebuilds packed.
    let packed = match current.root() {
        Some(root) => {
            rewritten_root_level(
                &source.free_topology,
                root,
                &updates,
                rewrite_all,
                final_inventory.capacity,
            )? != worth_store_physical_format::required_tree_level(
                final_inventory.free.len() as u64,
                final_inventory.capacity,
            )
        }
        None => false,
    };
    let mut planner = Planner {
        matcher,
        allowance,
        topology: &source.free_topology,
        generation,
        capacity: final_inventory.capacity,
        tree: current.tree_identity(),
        next_block: current.next_block(),
    };
    let root = match current.root() {
        _ if packed => repack::write(&mut planner, &final_inventory.free)?,
        Some(root) => {
            let roots = planner.rewrite(root, &updates, rewrite_all, true)?;
            planner.branch_to_root(roots)?
        }
        None => {
            let roots = planner.write_leaves(&final_inventory.free)?;
            planner.branch_to_root(roots)?
        }
    };
    let next_block = planner.next_block;
    let update_bytes = PlanningResidentAllowance::vector_bytes(&updates)?;
    drop((planner, updates));
    allowance.release(update_bytes);
    DurableFreeSpaceManifestHeader::new_with_tier_epoch(
        generation,
        current.tree_identity(),
        final_inventory.capacity,
        current.segment_page_capacity(),
        final_inventory.free.len() as u64,
        final_inventory.next_segment,
        final_inventory.next_page,
        final_inventory.next_extent,
        final_inventory.next_arena,
        current.tier_epoch_start(),
        current.arena_capacity(),
        current.arena_alignment(),
        next_block,
        root,
    )
    .ok_or(CandidateBuildDenial::Invalid)
}

fn diff_entries(
    selected: &[RecordFreeSpaceManifestEntry],
    final_entries: &[RecordFreeSpaceManifestEntry],
    updates: &mut Vec<Update>,
) {
    let (mut old, mut new) = (0, 0);
    while old < selected.len() || new < final_entries.len() {
        match (selected.get(old), final_entries.get(new)) {
            (Some(before), Some(after))
                if FreeSpaceKey::from(*before) < FreeSpaceKey::from(*after) =>
            {
                updates.push((FreeSpaceKey::from(*before), Change::Exhausted));
                old += 1;
            }
            (Some(before), Some(after))
                if FreeSpaceKey::from(*before) == FreeSpaceKey::from(*after) =>
            {
                if before != after {
                    updates.push((FreeSpaceKey::from(*after), Change::Available(*after)));
                }
                old += 1;
                new += 1;
            }
            (_, Some(after)) => {
                updates.push((FreeSpaceKey::from(*after), Change::Available(*after)));
                new += 1;
            }
            (Some(before), None) => {
                updates.push((FreeSpaceKey::from(*before), Change::Exhausted));
                old += 1;
            }
            (None, None) => break,
        }
    }
}

struct Planner<'a, 'observed> {
    matcher: &'a mut CanonicalCandidate<'observed>,
    allowance: &'a mut PlanningResidentAllowance,
    topology: &'a Topology,
    generation: u64,
    capacity: u16,
    tree: u64,
    next_block: u64,
}

impl Planner<'_, '_> {
    fn rewrite(
        &mut self,
        reference: FreeSpaceBlockReference,
        updates: &[Update],
        rewrite_all: bool,
        at_root: bool,
    ) -> Result<Vec<FreeSpaceBlockReference>, CandidateBuildDenial> {
        let block = lookup(self.topology, reference)?;
        if let Some(entries) = block.entries() {
            let count = entries
                .len()
                .checked_add(updates.len())
                .ok_or(CandidateBuildDenial::Invalid)?;
            let mut merged = self
                .allowance
                .reserve::<RecordFreeSpaceManifestEntry>(count)?;
            merge_entries(entries, updates, &mut merged);
            let roots = self.write_leaves(&merged)?;
            let bytes = PlanningResidentAllowance::vector_bytes(&merged)?;
            drop(merged);
            self.allowance.release(bytes);
            return Ok(roots);
        }
        let children = block.children().ok_or(CandidateBuildDenial::Invalid)?;
        let mut rewritten = self
            .allowance
            .reserve::<FreeSpaceBlockReference>(children.len())?;
        for (child, child_updates) in assign(children, updates) {
            if !rewrite_all && child_updates.is_empty() {
                self.allowance.grow(&mut rewritten, 1)?;
                rewritten.push(*child);
            } else {
                let child_roots = self.rewrite(*child, child_updates, rewrite_all, false)?;
                self.allowance.grow(&mut rewritten, child_roots.len())?;
                rewritten.extend_from_slice(&child_roots);
                let bytes = PlanningResidentAllowance::vector_bytes(&child_roots)?;
                drop(child_roots);
                self.allowance.release(bytes);
            }
        }
        // The publishing root keeps its one surviving child as the root.
        if at_root && !rewrite_all && rewritten.len() == 1 {
            return Ok(rewritten);
        }
        let roots = self.write_branches(&rewritten)?;
        let bytes = PlanningResidentAllowance::vector_bytes(&rewritten)?;
        drop(rewritten);
        self.allowance.release(bytes);
        Ok(roots)
    }

    /// Branches `roots` level by level until at most one remains.
    fn branch_to_root(
        &mut self,
        mut roots: Vec<FreeSpaceBlockReference>,
    ) -> Result<Option<FreeSpaceBlockReference>, CandidateBuildDenial> {
        while roots.len() > 1 {
            let next = self.write_branches(&roots)?;
            let bytes = PlanningResidentAllowance::vector_bytes(&roots)?;
            drop(roots);
            self.allowance.release(bytes);
            roots = next;
        }
        let root = roots.pop();
        let bytes = PlanningResidentAllowance::vector_bytes(&roots)?;
        drop(roots);
        self.allowance.release(bytes);
        Ok(root)
    }

    fn write_leaves(
        &mut self,
        entries: &[RecordFreeSpaceManifestEntry],
    ) -> Result<Vec<FreeSpaceBlockReference>, CandidateBuildDenial> {
        let chunks = entries.chunks(usize::from(self.capacity));
        let mut roots = self
            .allowance
            .reserve::<FreeSpaceBlockReference>(chunks.len())?;
        for chunk in chunks {
            roots.push(self.write_leaf(chunk)?);
        }
        Ok(roots)
    }

    fn write_branches(
        &mut self,
        children: &[FreeSpaceBlockReference],
    ) -> Result<Vec<FreeSpaceBlockReference>, CandidateBuildDenial> {
        let chunks = children.chunks(usize::from(self.capacity));
        let mut roots = self
            .allowance
            .reserve::<FreeSpaceBlockReference>(chunks.len())?;
        for chunk in chunks {
            roots.push(self.write_branch(chunk)?);
        }
        Ok(roots)
    }

    fn write_leaf(
        &mut self,
        chunk: &[RecordFreeSpaceManifestEntry],
    ) -> Result<FreeSpaceBlockReference, CandidateBuildDenial> {
        let block_id = self.allocate()?;
        let mut copied = self
            .allowance
            .reserve::<RecordFreeSpaceManifestEntry>(chunk.len())?;
        copied.extend_from_slice(chunk);
        let block = PhysicalFreeSpaceMembershipBlock::leaf(
            self.tree,
            self.generation,
            block_id,
            copied,
            self.capacity,
        )
        .ok_or(CandidateBuildDenial::Invalid)?;
        self.produce(block)
    }

    fn write_branch(
        &mut self,
        chunk: &[FreeSpaceBlockReference],
    ) -> Result<FreeSpaceBlockReference, CandidateBuildDenial> {
        let block_id = self.allocate()?;
        let level = chunk
            .first()
            .and_then(|first| first.level().checked_add(1))
            .ok_or(CandidateBuildDenial::Invalid)?;
        let mut copied = self
            .allowance
            .reserve::<FreeSpaceBlockReference>(chunk.len())?;
        copied.extend_from_slice(chunk);
        let block = PhysicalFreeSpaceMembershipBlock::branch(
            self.tree,
            self.generation,
            block_id,
            level,
            copied,
            self.capacity,
        )
        .ok_or(CandidateBuildDenial::Invalid)?;
        self.produce(block)
    }

    /// Encodes `block`, releases its owned backing and produces its frame.
    fn produce(
        &mut self,
        block: PhysicalFreeSpaceMembershipBlock,
    ) -> Result<FreeSpaceBlockReference, CandidateBuildDenial> {
        let bytes = encoding::free_block(&block, self.matcher.format, self.allowance)?;
        let reference = block
            .reference(durable_frame_seal(&bytes).expect("an encoded block is a sealed frame"));
        let block_bytes = block
            .owned_heap_bytes()
            .ok_or(CandidateBuildDenial::Invalid)?;
        drop(block);
        self.allowance.release(block_bytes);
        self.matcher.produce(
            RecordArtifactFile::FreeSpaceMembershipBlock {
                generation: self.generation,
                block: reference.block(),
            },
            bytes,
            self.allowance,
        )?;
        Ok(reference)
    }

    fn allocate(&mut self) -> Result<u64, CandidateBuildDenial> {
        let block = self.next_block;
        self.next_block = block.checked_add(1).ok_or(CandidateBuildDenial::Invalid)?;
        Ok(block)
    }
}

fn merge_entries(
    entries: &[RecordFreeSpaceManifestEntry],
    updates: &[Update],
    merged: &mut Vec<RecordFreeSpaceManifestEntry>,
) {
    let (mut old, mut new) = (0, 0);
    while old < entries.len() || new < updates.len() {
        match (entries.get(old), updates.get(new)) {
            (Some(before), Some((key, _))) if FreeSpaceKey::from(*before) < *key => {
                merged.push(*before);
                old += 1;
            }
            (Some(before), Some((key, change))) if FreeSpaceKey::from(*before) == *key => {
                if let Change::Available(after) = change {
                    merged.push(*after);
                }
                old += 1;
                new += 1;
            }
            (_, Some((_, change))) => {
                if let Change::Available(after) = change {
                    merged.push(*after);
                }
                new += 1;
            }
            (Some(before), None) => {
                merged.push(*before);
                old += 1;
            }
            (None, None) => break,
        }
    }
}
