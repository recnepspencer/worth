//! Index root publication, inline-root validation, and tree-height helpers
//! shared by incremental CoW checkpoints and compacted reclamation passes.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::{u32_to_usize, usize_to_u64};

use crate::pages::disk_index::{DiskIndex, DiskMeta};
use crate::pages::index_cache::{BlockCache, ChildrenCache, InternalCache};
use crate::pages::index_wire::{
    decode_children, encode_header, encode_roots, verify_children_raw, BlockPtr, DiskSlot,
    IndexContext, InlineRoots, ParsedHeader, INTERNAL_FANOUT, MAX_INLINE_ROOT_CHILDREN,
    MAX_INLINE_ROOT_CHILDREN_TOTAL, MAX_ROOTS_BYTES, MIN_ROOT_RECORD_BYTES, SLOTS_PER_LEAF,
};
use crate::pages::table::{PublishedIndex, Slot};
use crate::pages::{blocks_name, children_name, index_name};
use crate::{Error, Media, PageRef};

/// Tree height required to address `slot_count` slots (`0` when empty).
pub(super) fn required_height(slot_count: u64) -> Result<u32, Error> {
    if slot_count == 0 {
        return Ok(0);
    }
    let groups = slot_count.div_ceil(usize_to_u64(SLOTS_PER_LEAF));
    let fanout = usize_to_u64(INTERNAL_FANOUT);
    let mut height = 1u32;
    let mut cap = 1u64;
    while cap < groups {
        cap = cap.checked_mul(fanout).ok_or(Error::Exhausted)?;
        height += 1;
    }
    Ok(height)
}

pub(super) fn verify_demoted_roots(
    media: &dyn Media,
    prev: &DiskMeta,
    overlay: &BTreeMap<u64, (u64, Slot)>,
    new_roots: &[PageRef],
) -> Result<(), Error> {
    let next_slots: BTreeSet<u64> = new_roots.iter().map(|r| r.slot()).collect();
    let cname = children_name(prev.arena);
    for (&slot, &(entry, _)) in &prev.roots {
        if entry.live
            && entry.child_count > 0
            && !next_slots.contains(&slot)
            && !overlay.contains_key(&slot)
        {
            let raw = prev.read_children_raw(media, entry)?;
            verify_children_raw(
                &cname,
                prev.ctx.home,
                (slot, entry.generation),
                &raw,
                entry.child_count,
            )?;
        }
    }
    Ok(())
}

pub(super) fn select_inline_roots(
    media: &dyn Media,
    meta: &DiskMeta,
    block_cache: &mut BlockCache,
    internal_cache: &mut InternalCache,
    children_cache: &mut ChildrenCache,
    roots: &[PageRef],
    hint_count: usize,
) -> Result<InlineRoots, Error> {
    let cname = children_name(meta.arena);
    let mut validated: BTreeMap<u64, DiskSlot> = BTreeMap::new();
    for root in roots {
        let missing = || Error::PageMissing {
            slot: root.slot(),
            generation: root.generation(),
        };
        if root.slot() >= meta.slot_count {
            return Err(missing());
        }
        let entry = lookup_slot(media, meta, block_cache, internal_cache, root.slot())?;
        if !entry.live {
            return Err(missing());
        }
        if entry.generation != root.generation() {
            return Err(Error::StaleGeneration {
                slot: root.slot(),
                presented: root.generation(),
                current: entry.generation,
            });
        }
        if entry.child_count > 0 && children_cache.get(root.slot(), entry.generation).is_none() {
            let raw = meta.read_children_raw(media, entry)?;
            verify_children_raw(
                &cname,
                meta.ctx.home,
                (root.slot(), entry.generation),
                &raw,
                entry.child_count,
            )?;
        }
        validated.insert(root.slot(), entry);
    }
    let section_budget = MAX_ROOTS_BYTES.saturating_sub(8 + hint_count * 16);
    let max_roots = section_budget / MIN_ROOT_RECORD_BYTES;
    let mut selected: InlineRoots = validated
        .iter()
        .take(max_roots)
        .map(|(&slot, &entry)| (slot, (entry, None)))
        .collect();
    let mut child_budget = section_budget.saturating_sub(selected.len() * MIN_ROOT_RECORD_BYTES);
    let mut inlined = 0usize;
    for (&slot, (entry, inline)) in &mut selected {
        if entry.child_count == 0 {
            *inline = Some(Vec::new());
            continue;
        }
        let count = u32_to_usize(entry.child_count);
        let bytes_needed = count.saturating_mul(16);
        if count <= MAX_INLINE_ROOT_CHILDREN
            && inlined + count <= MAX_INLINE_ROOT_CHILDREN_TOTAL
            && bytes_needed <= child_budget
        {
            let decoded = if let Some(cached) = children_cache.get(slot, entry.generation) {
                cached.to_vec()
            } else {
                let raw = meta.read_children_raw(media, *entry)?;
                decode_children(
                    &cname,
                    meta.ctx.home,
                    (slot, entry.generation),
                    &raw,
                    entry.child_count,
                )?
            };
            inlined += decoded.len();
            child_budget -= bytes_needed;
            *inline = Some(decoded);
        }
    }
    Ok(selected)
}

fn lookup_slot(
    media: &dyn Media,
    meta: &DiskMeta,
    block_cache: &mut BlockCache,
    internal_cache: &mut InternalCache,
    slot: u64,
) -> Result<DiskSlot, Error> {
    if let Some(entry) = block_cache.slot(slot) {
        return Ok(entry);
    }
    let per_leaf = usize_to_u64(SLOTS_PER_LEAF);
    let group = slot / per_leaf;
    let index = usize::try_from(slot % per_leaf).unwrap_or(0);
    let leaf = meta.load_leaf_cached(media, group, internal_cache)?;
    block_cache.insert(group, leaf);
    leaf.get(index)
        .copied()
        .ok_or_else(|| Error::corrupt(&blocks_name(meta.arena), slot, "slot out of leaf"))
}

pub(super) fn publish_empty(
    media: &dyn Media,
    ctx: IndexContext,
    min_new_generation: u64,
    snapshot_seq: u64,
) -> Result<PublishedIndex, Error> {
    let meta = DiskMeta {
        ctx,
        slot_count: 0,
        min_new_generation,
        free_count: 0,
        arena: 0,
        root_ptr: BlockPtr::EMPTY,
        next_block_id: 0,
        tree_height: 0,
        children_bytes: 0,
        roots: InlineRoots::new(),
    };
    publish_root(
        media,
        meta,
        &[],
        (
            BlockCache::default(),
            InternalCache::default(),
            ChildrenCache::default(),
        ),
        snapshot_seq,
        Vec::new(),
        Vec::new(),
    )
}

pub(super) fn publish_root(
    media: &dyn Media,
    meta: DiskMeta,
    free_hints: &[(u64, u64)],
    caches: (BlockCache, InternalCache, ChildrenCache),
    snapshot_seq: u64,
    retiring_gens: Vec<(u64, u64)>,
    trimmed_slots: Vec<(u64, u64)>,
) -> Result<PublishedIndex, Error> {
    let roots_encoded = encode_roots(meta.ctx, &meta.roots, free_hints)?;
    let root_count = u32::try_from(meta.roots.len()).map_err(|_| Error::Exhausted)?;
    let hdr = ParsedHeader {
        slot_count: meta.slot_count,
        min_new_generation: meta.min_new_generation,
        free_count: meta.free_count,
        root_count,
        roots_bytes: usize_to_u64(roots_encoded.len()),
        children_bytes: meta.children_bytes,
        arena: meta.arena,
        root_ptr: meta.root_ptr,
        next_block_id: meta.next_block_id,
        tree_height: meta.tree_height,
    };
    let mut bytes = encode_header(meta.ctx, &hdr);
    bytes.extend_from_slice(&roots_encoded);
    let name = index_name(meta.ctx.index_id);
    media.atomic_replace(&name, &bytes)?;
    let disk = DiskIndex::from_published(name, meta, caches);
    Ok(PublishedIndex {
        disk,
        snapshot_seq,
        retiring_gens,
        trimmed_slots,
    })
}
