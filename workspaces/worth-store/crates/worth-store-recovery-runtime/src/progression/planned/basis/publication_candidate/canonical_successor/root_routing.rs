use worth_store_physical_format::{
    durable_frame_seal, CurrentPhysicalRecordPlacement, ManifestBlockReference,
    PersistedRecordIdentity, PhysicalRootRoutingBlock, RecordArtifactFile,
};

use super::super::{encoding, inventory, CandidateBuildDenial};
use super::CanonicalCandidate;
use crate::progression::planned::basis::RecoveryBaseImagePlan;
use crate::progression::planned::PlanningResidentAllowance;

mod capacity_transition;
mod shape;
use shape::{assign, lookup, rewritten_root_level};

type Update = (PersistedRecordIdentity, CurrentPhysicalRecordPlacement);
type IndexedBlock<'a> = ((u64, u64), &'a PhysicalRootRoutingBlock);

pub(super) fn derive(
    matcher: &mut CanonicalCandidate<'_>,
    base: &RecoveryBaseImagePlan,
    final_inventory: &inventory::FinalInventory,
    allowance: &mut PlanningResidentAllowance,
) -> Result<(Option<ManifestBlockReference>, u64), CandidateBuildDenial> {
    let selected = base.selected_root();
    if final_inventory.capacity != selected.node_capacity() {
        return capacity_transition::derive(matcher, base, final_inventory, allowance);
    }
    let (topology, updates, drops) = indexed_source_and_updates(base, final_inventory, allowance)?;
    // The publishing root step keeps a path-copied tree only at the packed
    // height for its final record count; otherwise it rebuilds packed.
    if let Some(root) = selected.routing_root() {
        let packed = worth_store_physical_format::required_tree_level(
            final_inventory.placements.len() as u64,
            final_inventory.capacity,
        );
        if rewritten_root_level(&topology, root, &updates, &drops, final_inventory.capacity)?
            != packed
        {
            release_indexed(allowance, topology, updates, drops)?;
            return capacity_transition::derive(matcher, base, final_inventory, allowance);
        }
    }
    let mut planner = Planner {
        matcher,
        allowance,
        topology: &topology,
        generation: base.destination_generation(),
        capacity: final_inventory.capacity,
        tree: selected.tree_identity(),
        next_block: selected.next_block(),
    };
    let mut roots = match selected.routing_root() {
        Some(root) => planner.rewrite(root, &updates, &drops)?,
        None => {
            let mut entries = planner
                .allowance
                .reserve::<CurrentPhysicalRecordPlacement>(updates.len())?;
            entries.extend(updates.iter().map(|(_, placement)| *placement));
            let roots = planner.write_leaves(&entries)?;
            let bytes = PlanningResidentAllowance::vector_bytes(&entries)?;
            drop(entries);
            planner.allowance.release(bytes);
            roots
        }
    };
    while roots.len() > 1 {
        let next = planner.write_branches(&roots)?;
        let bytes = PlanningResidentAllowance::vector_bytes(&roots)?;
        drop(roots);
        planner.allowance.release(bytes);
        roots = next;
    }
    let root = roots.pop();
    let root_bytes = PlanningResidentAllowance::vector_bytes(&roots)?;
    drop(roots);
    planner.allowance.release(root_bytes);
    let next_block = planner.next_block;
    release_indexed(allowance, topology, updates, drops)?;
    Ok((root, next_block))
}

fn release_indexed(
    allowance: &mut PlanningResidentAllowance,
    topology: Vec<IndexedBlock<'_>>,
    updates: Vec<Update>,
    drops: Vec<PersistedRecordIdentity>,
) -> Result<(), CandidateBuildDenial> {
    let bytes = PlanningResidentAllowance::vector_bytes(&topology)?
        .checked_add(PlanningResidentAllowance::vector_bytes(&updates)?)
        .and_then(|bytes| bytes.checked_add(PlanningResidentAllowance::vector_bytes(&drops).ok()?))
        .ok_or(CandidateBuildDenial::Invalid)?;
    drop((topology, updates, drops));
    allowance.release(bytes);
    Ok(())
}

/// The selected routes the final inventory no longer holds: records a
/// replayed step dropped or released, which the successor stops routing.
type Drops = Vec<PersistedRecordIdentity>;

fn indexed_source_and_updates<'a>(
    base: &'a RecoveryBaseImagePlan,
    final_inventory: &inventory::FinalInventory,
    allowance: &mut PlanningResidentAllowance,
) -> Result<(Vec<IndexedBlock<'a>>, Vec<Update>, Drops), CandidateBuildDenial> {
    let mut topology =
        allowance.reserve::<IndexedBlock<'a>>(base.selected_root_topology().len())?;
    let selected_count = base
        .selected_root_topology()
        .iter()
        .filter_map(|(_, block)| block.entries())
        .try_fold(0usize, |count, entries| count.checked_add(entries.len()))
        .ok_or(CandidateBuildDenial::Invalid)?;
    let mut selected = allowance.reserve::<Update>(selected_count)?;
    for (reference, block) in base.selected_root_topology() {
        topology.push(((reference.generation(), reference.block()), block));
        if let Some(entries) = block.entries() {
            selected.extend(entries.iter().map(|entry| (entry.record(), *entry)));
        }
    }
    topology.sort_unstable_by_key(|(key, _)| *key);
    selected.sort_unstable_by_key(|(key, _)| *key);
    if topology.windows(2).any(|pair| pair[0].0 == pair[1].0)
        || selected.windows(2).any(|pair| pair[0].0 == pair[1].0)
    {
        return Err(CandidateBuildDenial::Invalid);
    }
    let mut updates = allowance.reserve::<Update>(final_inventory.placements.len())?;
    for entry in &final_inventory.placements {
        let key = entry.record();
        if selected
            .binary_search_by_key(&key, |(record, _)| *record)
            .ok()
            .is_none_or(|index| selected[index].1 != *entry)
        {
            updates.push((key, *entry));
        }
    }
    let dropped = selected
        .iter()
        .filter(|(record, _)| {
            final_inventory
                .placements
                .binary_search_by_key(record, |placement| placement.record())
                .is_err()
        })
        .count();
    let mut drops = allowance.reserve::<PersistedRecordIdentity>(dropped)?;
    drops.extend(selected.iter().map(|(record, _)| *record).filter(|record| {
        final_inventory
            .placements
            .binary_search_by_key(record, |placement| placement.record())
            .is_err()
    }));
    let bytes = PlanningResidentAllowance::vector_bytes(&selected)?;
    drop(selected);
    allowance.release(bytes);
    Ok((topology, updates, drops))
}

struct Planner<'a, 'observed, 'topology> {
    matcher: &'a mut CanonicalCandidate<'observed>,
    allowance: &'a mut PlanningResidentAllowance,
    topology: &'topology [IndexedBlock<'topology>],
    generation: u64,
    capacity: u16,
    tree: u64,
    next_block: u64,
}

impl Planner<'_, '_, '_> {
    fn rewrite(
        &mut self,
        reference: ManifestBlockReference,
        updates: &[Update],
        drops: &[PersistedRecordIdentity],
    ) -> Result<Vec<ManifestBlockReference>, CandidateBuildDenial> {
        let block = lookup(self.topology, reference)?;
        if let Some(entries) = block.entries() {
            let count = entries
                .len()
                .checked_add(updates.len())
                .ok_or(CandidateBuildDenial::Invalid)?;
            let mut merged = self
                .allowance
                .reserve::<CurrentPhysicalRecordPlacement>(count)?;
            merge_entries(entries, updates, drops, &mut merged);
            let roots = self.write_leaves(&merged)?;
            let bytes = PlanningResidentAllowance::vector_bytes(&merged)?;
            drop(merged);
            self.allowance.release(bytes);
            return Ok(roots);
        }
        let children = block.children().ok_or(CandidateBuildDenial::Invalid)?;
        let mut rewritten = self
            .allowance
            .reserve::<ManifestBlockReference>(children.len())?;
        for (child, child_updates, child_drops) in assign(children, updates, drops) {
            if child_updates.is_empty() && child_drops.is_empty() {
                self.allowance.grow(&mut rewritten, 1)?;
                rewritten.push(*child);
            } else {
                let child_roots = self.rewrite(*child, child_updates, child_drops)?;
                self.allowance.grow(&mut rewritten, child_roots.len())?;
                rewritten.extend_from_slice(&child_roots);
                let bytes = PlanningResidentAllowance::vector_bytes(&child_roots)?;
                drop(child_roots);
                self.allowance.release(bytes);
            }
        }
        let roots = self.write_branches(&rewritten)?;
        let bytes = PlanningResidentAllowance::vector_bytes(&rewritten)?;
        drop(rewritten);
        self.allowance.release(bytes);
        Ok(roots)
    }

    fn write_leaves(
        &mut self,
        entries: &[CurrentPhysicalRecordPlacement],
    ) -> Result<Vec<ManifestBlockReference>, CandidateBuildDenial> {
        let chunks = entries.chunks(usize::from(self.capacity));
        let mut roots = self
            .allowance
            .reserve::<ManifestBlockReference>(chunks.len())?;
        for chunk in chunks {
            let block_id = self.allocate()?;
            let mut copied = self
                .allowance
                .reserve::<CurrentPhysicalRecordPlacement>(chunk.len())?;
            copied.extend_from_slice(chunk);
            let block = encoding::root_leaf(
                self.tree,
                self.generation,
                block_id,
                copied,
                self.capacity,
                self.allowance,
            )?;
            let bytes = encoding::root_block(&block, self.matcher.format, self.allowance)?;
            roots.push(block.reference(
                durable_frame_seal(&bytes).expect("an encoded block is a sealed frame"),
            ));
            let block_bytes = block
                .owned_heap_bytes()
                .ok_or(CandidateBuildDenial::Invalid)?;
            drop(block);
            self.allowance.release(block_bytes);
            self.matcher.produce(
                RecordArtifactFile::RootRoutingBlock {
                    generation: self.generation,
                    block: block_id,
                },
                bytes,
                self.allowance,
            )?;
        }
        Ok(roots)
    }

    fn write_branches(
        &mut self,
        children: &[ManifestBlockReference],
    ) -> Result<Vec<ManifestBlockReference>, CandidateBuildDenial> {
        let chunks = children.chunks(usize::from(self.capacity));
        let mut roots = self
            .allowance
            .reserve::<ManifestBlockReference>(chunks.len())?;
        for chunk in chunks {
            let block_id = self.allocate()?;
            let level = chunk[0]
                .level()
                .checked_add(1)
                .ok_or(CandidateBuildDenial::Invalid)?;
            let mut copied = self
                .allowance
                .reserve::<ManifestBlockReference>(chunk.len())?;
            copied.extend_from_slice(chunk);
            let block = PhysicalRootRoutingBlock::branch(
                self.tree,
                self.generation,
                block_id,
                level,
                copied,
                self.capacity,
            )
            .ok_or(CandidateBuildDenial::Invalid)?;
            let bytes = encoding::root_block(&block, self.matcher.format, self.allowance)?;
            roots.push(block.reference(
                durable_frame_seal(&bytes).expect("an encoded block is a sealed frame"),
            ));
            let block_bytes = block
                .owned_heap_bytes()
                .ok_or(CandidateBuildDenial::Invalid)?;
            drop(block);
            self.allowance.release(block_bytes);
            self.matcher.produce(
                RecordArtifactFile::RootRoutingBlock {
                    generation: self.generation,
                    block: block_id,
                },
                bytes,
                self.allowance,
            )?;
        }
        Ok(roots)
    }

    fn allocate(&mut self) -> Result<u64, CandidateBuildDenial> {
        let block = self.next_block;
        self.next_block = block.checked_add(1).ok_or(CandidateBuildDenial::Invalid)?;
        Ok(block)
    }
}

fn merge_entries(
    entries: &[CurrentPhysicalRecordPlacement],
    updates: &[Update],
    drops: &[PersistedRecordIdentity],
    merged: &mut Vec<CurrentPhysicalRecordPlacement>,
) {
    let mut existing = 0;
    let mut update = 0;
    while existing < entries.len() || update < updates.len() {
        match (entries.get(existing), updates.get(update)) {
            (Some(old), _) if drops.binary_search(&old.record()).is_ok() => {
                existing += 1;
            }
            (Some(old), Some((key, _))) if old.record() < *key => {
                merged.push(*old);
                existing += 1;
            }
            (Some(old), Some((key, new))) if old.record() == *key => {
                merged.push(*new);
                existing += 1;
                update += 1;
            }
            (_, Some((_, new))) => {
                merged.push(*new);
                update += 1;
            }
            (Some(old), None) => {
                merged.push(*old);
                existing += 1;
            }
            (None, None) => break,
        }
    }
}
