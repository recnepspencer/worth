//! Full reachability compaction encoder for explicit `Store::reclaim_pages`:
//! retires unreachable slots, trims trailing free slots (advancing
//! `min_new_generation`), and writes a compacted CoW arena (`blocks-<gen>.dat`
//! and `children-<gen>.dat`) outside the page mutex.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::usize_to_u64;

use crate::media::sync_full;
use crate::pages::checkpoint_view::CheckpointSnapshot;
use crate::pages::collection::SlotBits;
use crate::pages::cow_roots::{publish_root, required_height, select_inline_roots};
use crate::pages::disk_index::{groups_per_subtree, DiskMeta};
use crate::pages::index_cache::{BlockCache, ChildrenCache, InternalCache};
use crate::pages::index_wire::{
    append_children_record, encode_internal_block, encode_leaf_block, BlockPtr, DiskSlot,
    IndexContext, InlineRoots, InternalBlock, INTERNAL_FANOUT, MAX_INLINE_FREE_HINTS,
    SLOTS_PER_LEAF,
};
use crate::pages::table::{PublishedIndex, Slot};
use crate::pages::{blocks_name, children_name};
use crate::{Error, Media, PageRef};

pub(super) struct CompactInput<'a> {
    pub(super) snap: &'a CheckpointSnapshot,
    pub(super) overlay: &'a BTreeMap<u64, (u64, Slot)>,
    pub(super) slot_count: u64,
    pub(super) min_new_generation: u64,
    pub(super) snapshot_seq: u64,
    pub(super) reach: &'a SlotBits,
    pub(super) retiring: &'a BTreeSet<u64>,
    pub(super) ctx: IndexContext,
    pub(super) roots: &'a [PageRef],
}

pub(super) fn encode_compacted(
    media: &dyn Media,
    input: CompactInput<'_>,
) -> Result<PublishedIndex, Error> {
    let CompactInput {
        snap,
        overlay,
        slot_count,
        mut min_new_generation,
        snapshot_seq,
        reach,
        retiring,
        ctx,
        roots,
    } = input;

    let total = usize::try_from(slot_count).map_err(|_| Error::Exhausted)?;
    let mut slots = Vec::with_capacity(total);
    let mut children_buf = Vec::new();
    let mut children_cache = ChildrenCache::default();
    let mut retiring_gens = Vec::with_capacity(retiring.len());

    let disk_slots = snap.disk_slot_count();
    for (idx, &entry) in snap.disk_slots().iter().enumerate() {
        let slot = usize_to_u64(idx);
        if let Some((_, state)) = overlay.get(&slot) {
            push_overlay(
                ctx,
                slot,
                state,
                retiring,
                (
                    &mut slots,
                    &mut children_buf,
                    &mut children_cache,
                    &mut retiring_gens,
                ),
            )?;
        } else {
            push_disk(
                slot,
                entry,
                retiring,
                snap,
                reach,
                (&mut slots, &mut children_buf, &mut retiring_gens),
            )?;
        }
    }
    let fallback_gen = min_new_generation.saturating_sub(1);
    for slot in disk_slots..slot_count {
        match overlay.get(&slot) {
            Some((_, state)) => push_overlay(
                ctx,
                slot,
                state,
                retiring,
                (
                    &mut slots,
                    &mut children_buf,
                    &mut children_cache,
                    &mut retiring_gens,
                ),
            )?,
            None => slots.push(DiskSlot::free(fallback_gen)),
        }
    }

    // Trim trailing free slots whose generation can strictly advance.
    let mut new_end = slots.len();
    let mut trimmed_slots = Vec::new();
    while let Some(entry) = new_end.checked_sub(1).and_then(|i| slots.get(i)) {
        if entry.live {
            break;
        }
        let Some(next_gen) = entry.generation.checked_add(1) else {
            break;
        };
        min_new_generation = min_new_generation.max(next_gen);
        new_end -= 1;
        trimmed_slots.push((usize_to_u64(new_end), entry.generation));
    }
    slots.truncate(new_end);

    let mut free_count = 0u64;
    let mut free_hints = Vec::with_capacity(MAX_INLINE_FREE_HINTS);
    for (idx, entry) in slots.iter().enumerate() {
        if !entry.live {
            free_count += 1;
            if entry.generation < u64::MAX && free_hints.len() < MAX_INLINE_FREE_HINTS {
                free_hints.push((usize_to_u64(idx), entry.generation));
            }
        }
    }

    let final_slots = usize_to_u64(slots.len());
    if final_slots == 0 {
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
        return publish_root(
            media,
            meta,
            &[],
            (
                BlockCache::default(),
                InternalCache::default(),
                ChildrenCache::default(),
            ),
            snapshot_seq,
            retiring_gens,
            trimmed_slots,
        );
    }

    let arena = ctx.index_id;
    if !children_buf.is_empty() {
        let cname = children_name(arena);
        media.write_at(&cname, 0, &children_buf)?;
        sync_full(media, &cname)?;
    }

    let mut block_cache = BlockCache::default();
    let mut internal_cache = InternalCache::default();
    let (root_ptr, next_block_id, tree_height, blocks_buf) =
        build_compacted_tree(ctx, &slots, &mut block_cache, &mut internal_cache)?;
    let bname = blocks_name(arena);
    media.write_at(&bname, 0, &blocks_buf)?;
    sync_full(media, &bname)?;

    let mut meta = DiskMeta {
        ctx,
        slot_count: final_slots,
        min_new_generation,
        free_count,
        arena,
        root_ptr,
        next_block_id,
        tree_height,
        children_bytes: usize_to_u64(children_buf.len()),
        roots: InlineRoots::new(),
    };
    meta.roots = select_inline_roots(
        media,
        &meta,
        &mut block_cache,
        &mut internal_cache,
        &mut children_cache,
        roots,
        free_hints.len(),
    )?;
    publish_root(
        media,
        meta,
        &free_hints,
        (block_cache, internal_cache, children_cache),
        snapshot_seq,
        retiring_gens,
        trimmed_slots,
    )
}

fn push_overlay(
    ctx: IndexContext,
    slot: u64,
    state: &Slot,
    retiring: &BTreeSet<u64>,
    out: (
        &mut Vec<DiskSlot>,
        &mut Vec<u8>,
        &mut ChildrenCache,
        &mut Vec<(u64, u64)>,
    ),
) -> Result<(), Error> {
    let (slots, children_buf, children_cache, retiring_gens) = out;
    match state {
        Slot::Free { generation } | Slot::Retired { generation } => {
            slots.push(DiskSlot::free(*generation));
        }
        Slot::Live(live) if retiring.contains(&slot) => {
            retiring_gens.push((slot, live.generation));
            slots.push(DiskSlot::free(live.generation));
        }
        Slot::Live(live) => {
            let n = u32::try_from(live.children.len()).map_err(|_| Error::Exhausted)?;
            let off = if n > 0 {
                children_cache.insert(slot, live.generation, live.children.clone());
                append_children_record(
                    children_buf,
                    ctx.home,
                    (slot, live.generation),
                    &live.children,
                )?
            } else {
                0
            };
            slots.push(DiskSlot::live(live.generation, live.len, n, off));
        }
    }
    Ok(())
}

fn push_disk(
    slot: u64,
    entry: DiskSlot,
    retiring: &BTreeSet<u64>,
    snap: &CheckpointSnapshot,
    reach: &SlotBits,
    out: (&mut Vec<DiskSlot>, &mut Vec<u8>, &mut Vec<(u64, u64)>),
) -> Result<(), Error> {
    let (slots, children_buf, retiring_gens) = out;
    if entry.live && retiring.contains(&slot) {
        retiring_gens.push((slot, entry.generation));
        slots.push(DiskSlot::free(entry.generation));
    } else if entry.live {
        let off = if entry.child_count > 0 {
            let raw = if reach.contains(slot) {
                snap.children_raw_verified(entry)?
            } else {
                snap.children_raw_checked(slot, entry)?
            };
            let start = usize_to_u64(children_buf.len());
            children_buf.extend_from_slice(raw);
            start
        } else {
            0
        };
        slots.push(DiskSlot::live(
            entry.generation,
            entry.len,
            entry.child_count,
            off,
        ));
    } else {
        slots.push(DiskSlot::free(entry.generation));
    }
    Ok(())
}

fn build_compacted_tree(
    ctx: IndexContext,
    slots: &[DiskSlot],
    block_cache: &mut BlockCache,
    internal_cache: &mut InternalCache,
) -> Result<(BlockPtr, u64, u32, Vec<u8>), Error> {
    let tree_height = required_height(usize_to_u64(slots.len()))?;
    let mut blocks_buf = Vec::new();
    let mut next_block = 0u64;
    let mut level_ptrs = Vec::new();

    for (group_idx, chunk) in slots.chunks(SLOTS_PER_LEAF).enumerate() {
        let group = usize_to_u64(group_idx);
        let mut arr = [DiskSlot::free(0); SLOTS_PER_LEAF];
        if let Some(dst) = arr.get_mut(..chunk.len()) {
            dst.copy_from_slice(chunk);
        }
        let ptr = BlockPtr {
            block_id: next_block,
            written_gen: ctx.index_id,
        };
        next_block = next_block.checked_add(1).ok_or(Error::Exhausted)?;
        blocks_buf.extend_from_slice(&encode_leaf_block(ctx.home, ptr, group, chunk.len(), &arr));
        block_cache.insert(group, arr);
        level_ptrs.push(ptr);
    }

    for level in 1..tree_height {
        let level_u16 = u16::try_from(level).map_err(|_| Error::Exhausted)?;
        let stride = groups_per_subtree(level)?;
        let mut next_level = Vec::new();
        for (parent_idx, chunk) in level_ptrs.chunks(INTERNAL_FANOUT).enumerate() {
            let first_group = usize_to_u64(parent_idx)
                .checked_mul(stride)
                .ok_or(Error::Exhausted)?;
            let mut children = [BlockPtr::EMPTY; INTERNAL_FANOUT];
            if let Some(dst) = children.get_mut(..chunk.len()) {
                dst.copy_from_slice(chunk);
            }
            let blk = InternalBlock {
                level: level_u16,
                child_count: u16::try_from(chunk.len()).map_err(|_| Error::Exhausted)?,
                first_group,
                children,
            };
            let ptr = BlockPtr {
                block_id: next_block,
                written_gen: ctx.index_id,
            };
            next_block = next_block.checked_add(1).ok_or(Error::Exhausted)?;
            blocks_buf.extend_from_slice(&encode_internal_block(ctx.home, ptr, &blk));
            internal_cache.insert(ptr.block_id, ptr.written_gen, blk);
            next_level.push(ptr);
        }
        level_ptrs = next_level;
    }

    let root = level_ptrs.first().copied().ok_or(Error::Exhausted)?;
    Ok((root, next_block, tree_height, blocks_buf))
}
