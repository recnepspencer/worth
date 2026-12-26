//! Immutable `DiskMeta` tree traversal and external children reads (usable
//! outside the page mutex for lock-free cold reads and CoW checkpoints).

use worth_id::usize_to_u64;

use super::DiskMeta;
use crate::pages::index_cache::InternalCache;
use crate::pages::index_wire::{
    children_wire_bytes, decode_children, decode_internal_block, decode_leaf_block, BlockPtr,
    DiskSlot, InternalBlock, INTERNAL_FANOUT, MAX_CHILDREN_RECORD_BYTES, SLOTS_PER_LEAF,
};
use crate::pages::{blocks_name, children_name, INDEX_BLOCK_BYTES};
use crate::{Error, Media, PageRef};

/// Number of leaf groups covered by one subtree at `level` (`level = 0` is 1 leaf).
pub(in crate::pages) fn groups_per_subtree(level: u32) -> Result<u64, Error> {
    let fanout = usize_to_u64(INTERNAL_FANOUT);
    fanout.checked_pow(level).ok_or(Error::Exhausted)
}

impl DiskMeta {
    pub(in crate::pages) fn read_block_raw(
        &self,
        media: &dyn Media,
        block_id: u64,
    ) -> Result<Vec<u8>, Error> {
        let name = blocks_name(self.arena);
        if block_id >= self.next_block_id {
            return Err(Error::corrupt(&name, 0, "block id past arena end"));
        }
        let offset = block_id
            .checked_mul(usize_to_u64(INDEX_BLOCK_BYTES))
            .ok_or_else(|| Error::corrupt(&name, 0, "block offset overflow"))?;
        media.read_range(&name, offset, INDEX_BLOCK_BYTES)
    }

    pub(in crate::pages) fn load_internal(
        &self,
        media: &dyn Media,
        ptr: BlockPtr,
        level: u16,
        first_group: u64,
    ) -> Result<InternalBlock, Error> {
        let name = blocks_name(self.arena);
        let raw = self.read_block_raw(media, ptr.block_id)?;
        decode_internal_block(
            &name,
            self.ctx.home,
            ptr,
            level,
            first_group,
            self.next_block_id,
            &raw,
        )
    }

    pub(in crate::pages) fn load_leaf(
        &self,
        media: &dyn Media,
        ptr: BlockPtr,
        group: u64,
    ) -> Result<[DiskSlot; SLOTS_PER_LEAF], Error> {
        let name = blocks_name(self.arena);
        let raw = self.read_block_raw(media, ptr.block_id)?;
        decode_leaf_block(&name, self.ctx.home, ptr, group, &raw, self.children_bytes)
    }

    pub(in crate::pages) fn load_leaf_cached(
        &self,
        media: &dyn Media,
        group: u64,
        internals: &mut InternalCache,
    ) -> Result<[DiskSlot; SLOTS_PER_LEAF], Error> {
        if self.tree_height == 0 || self.root_ptr.is_empty() {
            return Err(Error::corrupt(
                &blocks_name(self.arena),
                0,
                "empty CoW tree on lookup",
            ));
        }
        let mut ptr = self.root_ptr;
        let mut first_group = 0u64;
        for level in (1..self.tree_height).rev() {
            let level_u16 = u16::try_from(level).map_err(|_| Error::Exhausted)?;
            let blk = if let Some(cached) = internals.get(ptr.block_id, ptr.written_gen) {
                cached.clone()
            } else {
                let loaded = self.load_internal(media, ptr, level_u16, first_group)?;
                internals.insert(ptr.block_id, ptr.written_gen, loaded.clone());
                loaded
            };
            let stride = groups_per_subtree(level - 1)?;
            let rel = group
                .checked_sub(first_group)
                .ok_or_else(|| Error::corrupt(&blocks_name(self.arena), 0, "group underflow"))?;
            let child_idx = usize::try_from(rel / stride).map_err(|_| Error::Exhausted)?;
            if child_idx >= usize::from(blk.child_count) {
                return Err(Error::corrupt(
                    &blocks_name(self.arena),
                    0,
                    "group past internal child_count",
                ));
            }
            ptr = blk
                .children
                .get(child_idx)
                .copied()
                .ok_or(Error::Exhausted)?;
            first_group += usize_to_u64(child_idx) * stride;
        }
        self.load_leaf(media, ptr, group)
    }

    pub(in crate::pages) fn load_children(
        &self,
        media: &dyn Media,
        page: PageRef,
        entry: DiskSlot,
    ) -> Result<Vec<PageRef>, Error> {
        if !entry.live || entry.child_count == 0 {
            return Ok(Vec::new());
        }
        let raw = self.read_children_raw(media, entry)?;
        let cname = children_name(self.arena);
        decode_children(
            &cname,
            self.ctx.home,
            (page.slot(), entry.generation),
            &raw,
            entry.child_count,
        )
    }

    pub(in crate::pages) fn read_children_raw(
        &self,
        media: &dyn Media,
        entry: DiskSlot,
    ) -> Result<Vec<u8>, Error> {
        let cname = children_name(self.arena);
        let len = children_wire_bytes(&cname, entry.child_count)?;
        if len > MAX_CHILDREN_RECORD_BYTES
            || entry
                .child_offset
                .checked_add(usize_to_u64(len))
                .is_none_or(|end| end > self.children_bytes)
        {
            return Err(Error::corrupt(&cname, 0, "children record out of bounds"));
        }
        media.read_range(&cname, entry.child_offset, len)
    }

    pub(in crate::pages) fn for_each_slot(
        &self,
        media: &dyn Media,
        mut visit: impl FnMut(u64, DiskSlot) -> Result<(), Error>,
    ) -> Result<(), Error> {
        if self.slot_count == 0 || self.tree_height == 0 {
            return Ok(());
        }
        self.walk_subtree(media, self.root_ptr, self.tree_height - 1, 0, &mut visit)
    }

    fn walk_subtree(
        &self,
        media: &dyn Media,
        ptr: BlockPtr,
        level: u32,
        first_group: u64,
        visit: &mut impl FnMut(u64, DiskSlot) -> Result<(), Error>,
    ) -> Result<(), Error> {
        if level == 0 {
            let entries = self.load_leaf(media, ptr, first_group)?;
            let per_leaf = usize_to_u64(SLOTS_PER_LEAF);
            let base = first_group * per_leaf;
            let rem = self.slot_count.saturating_sub(base).min(per_leaf);
            let count = usize::try_from(rem).unwrap_or(SLOTS_PER_LEAF);
            for (i, &entry) in entries.iter().take(count).enumerate() {
                visit(base + usize_to_u64(i), entry)?;
            }
            return Ok(());
        }
        let level_u16 = u16::try_from(level).map_err(|_| Error::Exhausted)?;
        let blk = self.load_internal(media, ptr, level_u16, first_group)?;
        let stride = groups_per_subtree(level - 1)?;
        for (idx, &child) in blk
            .children
            .iter()
            .take(usize::from(blk.child_count))
            .enumerate()
        {
            let child_first = first_group + usize_to_u64(idx) * stride;
            self.walk_subtree(media, child, level - 1, child_first, visit)?;
        }
        Ok(())
    }
}
