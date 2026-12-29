//! Incremental copy-on-write 4 KiB index-block encoder (`WRSTPIX3`).
//!
//! Runs completely outside the page mutex: reads at most the `O(changed_blocks)`
//! leaf and internal blocks touched by the dirty overlay, appends only new
//! external child records and dirty 4 KiB CoW blocks, fsyncs both, and writes
//! the `<= 4 KiB` index root via `atomic_replace`.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::usize_to_u64;

use crate::media::sync_full;
use crate::pages::cow_roots::{
    publish_empty, publish_root, required_height, select_inline_roots, verify_demoted_roots,
};
use crate::pages::disk_index::{groups_per_subtree, DiskMeta};
use crate::pages::index_cache::{BlockCache, ChildrenCache, InternalCache};
use crate::pages::index_wire::{
    append_children_record, encode_internal_block, encode_leaf_block, BlockPtr, DiskSlot,
    IndexContext, InlineRoots, InternalBlock, INTERNAL_FANOUT, MAX_INLINE_FREE_HINTS,
    SLOTS_PER_LEAF,
};
use crate::pages::table::{PublishedIndex, Slot};
use crate::pages::{blocks_name, children_name, index_name, INDEX_BLOCK_BYTES};
use crate::{Error, Media, PageRef};

pub(super) struct IncrementalInput<'a> {
    pub(super) prev: Option<DiskMeta>,
    pub(super) caches: (BlockCache, InternalCache, ChildrenCache),
    pub(super) overlay: &'a BTreeMap<u64, (u64, Slot)>,
    pub(super) slot_count: u64,
    pub(super) min_new_generation: u64,
    pub(super) snapshot_seq: u64,
    pub(super) free_hints: &'a [(u64, u64)],
    pub(super) ctx: IndexContext,
    pub(super) roots: &'a [PageRef],
}

/// Encodes and syncs only the dirty 4 KiB CoW index blocks and new child
/// records for an ordinary incremental checkpoint (`O(changed_blocks)`).
pub(super) fn encode_incremental(
    media: &dyn Media,
    input: IncrementalInput<'_>,
) -> Result<PublishedIndex, Error> {
    let IncrementalInput {
        prev,
        caches: (mut block_cache, mut internal_cache, mut children_cache),
        overlay,
        slot_count,
        min_new_generation,
        snapshot_seq,
        free_hints,
        ctx,
        roots,
    } = input;

    if let Some(prev_meta) = &prev {
        verify_demoted_roots(media, prev_meta, overlay, roots)?;
    }

    if slot_count == 0 {
        if let Some(root) = roots.first() {
            return Err(Error::PageMissing {
                slot: root.slot(),
                generation: root.generation(),
            });
        }
        return publish_empty(
            media,
            ctx,
            min_new_generation,
            snapshot_seq,
            (block_cache, internal_cache, children_cache),
        );
    }

    let prev_slots = prev.as_ref().map_or(0, |d| d.slot_count);
    let arena = prev
        .as_ref()
        .filter(|d| d.arena != 0)
        .map_or(ctx.index_id, |d| d.arena);
    let base_children = prev.as_ref().map_or(0, |d| d.children_bytes);
    let first_new_block = prev.as_ref().map_or(0, |d| d.next_block_id);
    let mut next_block = first_new_block;

    // 1. Append only newly written overlay pages' child records to children-<arena>.dat.
    let mut new_children_buf = Vec::new();
    let mut child_offsets: BTreeMap<u64, u64> = BTreeMap::new();
    for (&slot, (_, state)) in overlay {
        if slot >= slot_count {
            continue;
        }
        if let Slot::Live(live) = state
            && !live.children.is_empty()
        {
            let rel = append_children_record(
                &mut new_children_buf,
                ctx.home,
                (slot, live.generation),
                &live.children,
            )?;
            let off = base_children.checked_add(rel).ok_or(Error::Exhausted)?;
            child_offsets.insert(slot, off);
            children_cache.insert(slot, live.generation, live.children.clone());
        }
    }
    if !new_children_buf.is_empty() {
        let cname = children_name(arena);
        media.write_at(&cname, base_children, &new_children_buf)?;
        sync_full(media, &cname)?;
    }
    let children_bytes = base_children
        .checked_add(usize_to_u64(new_children_buf.len()))
        .ok_or(Error::Exhausted)?;

    // 2. Determine dirty leaf groups from overlay + newly extended tail slots.
    let per_leaf = usize_to_u64(SLOTS_PER_LEAF);
    let mut dirty_groups: BTreeSet<u64> = overlay
        .keys()
        .copied()
        .filter(|&slot| slot < slot_count)
        .map(|slot| slot / per_leaf)
        .collect();
    if slot_count > prev_slots {
        let first_ext = prev_slots / per_leaf;
        let last_ext = (slot_count - 1) / per_leaf;
        for group in first_ext..=last_ext {
            dirty_groups.insert(group);
        }
    }

    // 3. Encode only dirty 4 KiB leaf blocks and update exact free_count.
    let mut free_count = prev.as_ref().map_or(0, |d| d.free_count);
    let fallback_gen = min_new_generation.saturating_sub(1);
    let mut blocks_buf = Vec::new();
    let mut dirty_ptrs: BTreeMap<u64, BlockPtr> = BTreeMap::new();

    for group in dirty_groups {
        let base_slot = group * per_leaf;
        let entry_count = usize::try_from(slot_count.saturating_sub(base_slot).min(per_leaf))
            .unwrap_or(SLOTS_PER_LEAF);
        let mut entries = if base_slot < prev_slots {
            if let Some(cached) = block_cache.get(group) {
                *cached
            } else if let Some(prev_meta) = &prev {
                prev_meta.load_leaf_cached(media, group, &mut internal_cache)?
            } else {
                [DiskSlot::free(fallback_gen); SLOTS_PER_LEAF]
            }
        } else {
            [DiskSlot::free(fallback_gen); SLOTS_PER_LEAF]
        };

        for idx in 0..entry_count {
            let slot = base_slot + usize_to_u64(idx);
            let existed = slot < prev_slots;
            let was_live = existed && entries.get(idx).is_some_and(|e| e.live);
            let new_entry = if let Some((_, state)) = overlay.get(&slot) {
                match state {
                    Slot::Free { generation } | Slot::Retired { generation } => {
                        DiskSlot::free(*generation)
                    }
                    Slot::Live(live) => {
                        let count =
                            u32::try_from(live.children.len()).map_err(|_| Error::Exhausted)?;
                        let off = if count > 0 {
                            child_offsets.get(&slot).copied().unwrap_or(0)
                        } else {
                            0
                        };
                        DiskSlot::live(live.generation, live.len, count, off)
                    }
                }
            } else if existed {
                entries
                    .get(idx)
                    .copied()
                    .unwrap_or_else(|| DiskSlot::free(fallback_gen))
            } else {
                DiskSlot::free(fallback_gen)
            };
            if existed {
                if was_live && !new_entry.live {
                    free_count += 1;
                } else if !was_live && new_entry.live {
                    free_count = free_count.saturating_sub(1);
                }
            } else if !new_entry.live {
                free_count += 1;
            }
            if let Some(dst) = entries.get_mut(idx) {
                *dst = new_entry;
            }
        }

        let ptr = BlockPtr {
            block_id: next_block,
            written_gen: ctx.index_id,
        };
        next_block = next_block.checked_add(1).ok_or(Error::Exhausted)?;
        let raw = encode_leaf_block(ctx.home, ptr, group, entry_count, &entries);
        blocks_buf.extend_from_slice(&raw);
        block_cache.insert(group, entries);
        dirty_ptrs.insert(group, ptr);
    }

    // 4. Path-copy internal CoW blocks from level 1 up to target_height - 1.
    let target_height = required_height(slot_count)?;
    let prev_height = prev.as_ref().map_or(0, |d| d.tree_height);
    let prev_root = prev.as_ref().map_or(BlockPtr::EMPTY, |d| d.root_ptr);
    let root_ptr = if dirty_ptrs.is_empty() && target_height == prev_height {
        prev_root
    } else {
        path_copy_internals(
            media,
            prev.as_ref(),
            &mut internal_cache,
            ctx,
            (prev_height, prev_root, target_height),
            dirty_ptrs,
            &mut next_block,
            &mut blocks_buf,
        )?
    };

    if !blocks_buf.is_empty() {
        let bname = blocks_name(arena);
        let offset = first_new_block
            .checked_mul(usize_to_u64(INDEX_BLOCK_BYTES))
            .ok_or(Error::Exhausted)?;
        media.write_at(&bname, offset, &blocks_buf)?;
        sync_full(media, &bname)?;
    }

    let mut meta = DiskMeta {
        ctx,
        slot_count,
        min_new_generation,
        free_count,
        arena,
        root_ptr,
        next_block_id: next_block,
        tree_height: target_height,
        children_bytes,
        roots: InlineRoots::new(),
    };

    // 5. Validate manifest roots and encode <= 4 KiB index root file.
    let hints: Vec<(u64, u64)> = free_hints
        .iter()
        .copied()
        .filter(|&(slot, generation)| slot < slot_count && generation < u64::MAX)
        .take(MAX_INLINE_FREE_HINTS)
        .collect();
    meta.roots = select_inline_roots(
        media,
        &meta,
        &mut block_cache,
        &mut internal_cache,
        &mut children_cache,
        roots,
        hints.len(),
    )?;
    publish_root(
        media,
        meta,
        &hints,
        (block_cache, internal_cache, children_cache),
        snapshot_seq,
        Vec::new(),
        Vec::new(),
    )
}

#[allow(clippy::too_many_arguments)]
fn path_copy_internals(
    media: &dyn Media,
    prev: Option<&DiskMeta>,
    internal_cache: &mut InternalCache,
    ctx: IndexContext,
    (prev_height, prev_root, target_height): (u32, BlockPtr, u32),
    mut level_dirty: BTreeMap<u64, BlockPtr>,
    next_block: &mut u64,
    blocks_buf: &mut Vec<u8>,
) -> Result<BlockPtr, Error> {
    let fanout = usize_to_u64(INTERNAL_FANOUT);
    for level in 1..target_height {
        let stride = groups_per_subtree(level)?;
        let mut by_parent: BTreeMap<u64, Vec<(usize, BlockPtr)>> = BTreeMap::new();
        for (idx, ptr) in level_dirty {
            let parent_idx = idx / fanout;
            let child_slot = usize::try_from(idx % fanout).unwrap_or(0);
            by_parent
                .entry(parent_idx)
                .or_default()
                .push((child_slot, ptr));
        }
        if level == prev_height && !prev_root.is_empty() && !by_parent.contains_key(&0) {
            by_parent.insert(0, Vec::new());
        }
        let mut next_dirty: BTreeMap<u64, BlockPtr> = BTreeMap::new();
        for (parent_idx, updates) in by_parent {
            let first_group = parent_idx.checked_mul(stride).ok_or(Error::Exhausted)?;
            let mut blk = load_existing_internal(
                media,
                prev,
                internal_cache,
                level,
                prev_height,
                prev_root,
                first_group,
            )?;
            for (child_slot, ptr) in updates {
                if let Some(dst) = blk.children.get_mut(child_slot) {
                    *dst = ptr;
                }
                let needed = u16::try_from(child_slot + 1).map_err(|_| Error::Exhausted)?;
                blk.child_count = blk.child_count.max(needed);
            }
            let ptr = BlockPtr {
                block_id: *next_block,
                written_gen: ctx.index_id,
            };
            *next_block = next_block.checked_add(1).ok_or(Error::Exhausted)?;
            let raw = encode_internal_block(ctx.home, ptr, &blk);
            blocks_buf.extend_from_slice(&raw);
            internal_cache.insert(ptr.block_id, ptr.written_gen, blk);
            next_dirty.insert(parent_idx, ptr);
        }
        level_dirty = next_dirty;
    }
    level_dirty
        .get(&0)
        .copied()
        .ok_or_else(|| Error::corrupt(&index_name(ctx.index_id), 0, "missing CoW root"))
}

fn load_existing_internal(
    media: &dyn Media,
    prev: Option<&DiskMeta>,
    internal_cache: &mut InternalCache,
    level: u32,
    prev_height: u32,
    prev_root: BlockPtr,
    first_group: u64,
) -> Result<InternalBlock, Error> {
    let level_u16 = u16::try_from(level).map_err(|_| Error::Exhausted)?;
    let empty = || InternalBlock {
        level: level_u16,
        child_count: 0,
        first_group,
        children: [BlockPtr::EMPTY; INTERNAL_FANOUT],
    };
    let Some(prev_meta) = prev else {
        return Ok(empty());
    };
    if level == prev_height && first_group == 0 && !prev_root.is_empty() {
        let mut blk = empty();
        blk.child_count = 1;
        if let Some(first) = blk.children.get_mut(0) {
            *first = prev_root;
        }
        return Ok(blk);
    }
    if level >= prev_height || prev_root.is_empty() {
        return Ok(empty());
    }
    let old_span = groups_per_subtree(prev_height - 1)?;
    if first_group >= old_span {
        return Ok(empty());
    }
    let mut ptr = prev_root;
    let mut cur_first = 0u64;
    for cur in (level..prev_height).rev() {
        let cur_u16 = u16::try_from(cur).map_err(|_| Error::Exhausted)?;
        let blk = if let Some(cached) = internal_cache.get(ptr.block_id, ptr.written_gen) {
            cached.clone()
        } else {
            let loaded = prev_meta.load_internal(media, ptr, cur_u16, cur_first)?;
            internal_cache.insert(ptr.block_id, ptr.written_gen, loaded.clone());
            loaded
        };
        if cur == level {
            return Ok(if cur_first == first_group {
                blk
            } else {
                empty()
            });
        }
        let child_stride = groups_per_subtree(cur - 1)?;
        let Some(rel) = first_group.checked_sub(cur_first) else {
            return Ok(empty());
        };
        let idx = usize::try_from(rel / child_stride).map_err(|_| Error::Exhausted)?;
        if idx >= usize::from(blk.child_count) {
            return Ok(empty());
        }
        ptr = blk.children.get(idx).copied().unwrap_or(BlockPtr::EMPTY);
        if ptr.is_empty() {
            return Ok(empty());
        }
        cur_first += usize_to_u64(idx) * child_stride;
    }
    Ok(empty())
}
