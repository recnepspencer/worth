//! Lazy handle onto a durable `WRSTPIX3` copy-on-write paged index with single
//! `<= 4 KiB` cold-open root read, bounded 4 KiB CoW block caches, and bounded
//! on-demand external children reads.

mod meta;

use std::collections::BTreeSet;

use worth_id::usize_to_u64;

pub(super) use meta::groups_per_subtree;

use crate::pages::index_cache::{BlockCache, ChildrenCache, InternalCache};
use crate::pages::index_wire::{
    decode_header, decode_roots, BlockPtr, DiskSlot, IndexContext, InlineRoots, HEADER_BYTES,
    MAX_PREFIX_BYTES, MAX_ROOTS_BYTES, MIN_ROOT_RECORD_BYTES, SLOTS_PER_LEAF,
};
use crate::{Error, Media, PageRef};

/// Immutable metadata snapshot of a published `DiskIndex` for lock-free
/// off-mutex checkpoint encoding.
#[derive(Clone)]
pub(super) struct DiskMeta {
    pub(super) ctx: IndexContext,
    pub(super) slot_count: u64,
    pub(super) min_new_generation: u64,
    pub(super) free_count: u64,
    pub(super) arena: u64,
    pub(super) root_ptr: BlockPtr,
    pub(super) next_block_id: u64,
    pub(super) tree_height: u32,
    pub(super) children_bytes: u64,
    pub(super) roots: InlineRoots,
}

/// Lazy handle onto a durable `WRSTPIX3` copy-on-write page index.
pub(super) struct DiskIndex {
    pub(super) name: String,
    pub(super) meta: DiskMeta,
    cache: BlockCache,
    internal_cache: InternalCache,
    children_cache: ChildrenCache,
}

impl DiskIndex {
    /// Opens an existing `WRSTPIX3` index root in a single `<= 4 KiB` read.
    pub(super) fn open(
        media: &dyn Media,
        name: String,
        ctx: IndexContext,
        expected_roots: &[PageRef],
    ) -> Result<(Self, Vec<(u64, u64)>), Error> {
        let file_len = media
            .stat(&name)?
            .ok_or_else(|| Error::NotFound { name: name.clone() })?;
        if file_len < usize_to_u64(HEADER_BYTES) {
            return Err(Error::corrupt(&name, 0, "truncated WRSTPIX3 header"));
        }
        let max_prefix = usize_to_u64(MAX_PREFIX_BYTES);
        let initial_len = usize::try_from(file_len.min(max_prefix)).unwrap_or(MAX_PREFIX_BYTES);
        let prefix = media.read_range(&name, 0, initial_len)?;
        let header_slice = prefix
            .get(..HEADER_BYTES)
            .ok_or_else(|| Error::corrupt(&name, 0, "short WRSTPIX3 header"))?;
        let hdr = decode_header(&name, header_slice, file_len, ctx)?;
        let roots_end = usize::try_from(usize_to_u64(HEADER_BYTES) + hdr.roots_bytes)
            .map_err(|_| Error::corrupt(&name, 36, "roots section exceeds prefix"))?;
        let roots_slice = prefix
            .get(HEADER_BYTES..roots_end)
            .ok_or_else(|| Error::corrupt(&name, usize_to_u64(HEADER_BYTES), "short roots"))?;
        let (roots, free_hints) = decode_roots(&name, roots_slice, ctx, &hdr)?;

        let distinct_expected: BTreeSet<u64> = expected_roots.iter().map(|r| r.slot()).collect();
        let max_inline_slots =
            MAX_ROOTS_BYTES.saturating_sub(8 + free_hints.len() * 16) / MIN_ROOT_RECORD_BYTES;
        let overflow_possible = distinct_expected.len() > max_inline_slots
            && hdr
                .roots_bytes
                .saturating_add(usize_to_u64(MIN_ROOT_RECORD_BYTES))
                > usize_to_u64(MAX_ROOTS_BYTES);
        for expected in expected_roots {
            if let Some((entry, _)) = roots.get(&expected.slot()) {
                if !entry.live || entry.generation != expected.generation() {
                    return Err(Error::corrupt(
                        &name,
                        usize_to_u64(HEADER_BYTES),
                        "manifest root mismatched in WRSTPIX3",
                    ));
                }
            } else if !overflow_possible || expected.slot() >= hdr.slot_count {
                return Err(Error::corrupt(
                    &name,
                    usize_to_u64(HEADER_BYTES),
                    "manifest root absent or out of bounds in WRSTPIX3",
                ));
            }
        }
        let meta = DiskMeta {
            ctx,
            slot_count: hdr.slot_count,
            min_new_generation: hdr.min_new_generation,
            free_count: hdr.free_count,
            arena: hdr.arena,
            root_ptr: hdr.root_ptr,
            next_block_id: hdr.next_block_id,
            tree_height: hdr.tree_height,
            children_bytes: hdr.children_bytes,
            roots,
        };
        Ok((
            Self {
                name,
                meta,
                cache: BlockCache::default(),
                internal_cache: InternalCache::default(),
                children_cache: ChildrenCache::default(),
            },
            free_hints,
        ))
    }

    pub(super) fn from_published(
        name: String,
        meta: DiskMeta,
        caches: (BlockCache, InternalCache, ChildrenCache),
    ) -> Self {
        let (cache, internal_cache, children_cache) = caches;
        Self {
            name,
            meta,
            cache,
            internal_cache,
            children_cache,
        }
    }

    pub(super) fn snapshot_meta(&self) -> DiskMeta {
        self.meta.clone()
    }

    pub(super) fn snapshot_caches(&self) -> (BlockCache, InternalCache, ChildrenCache) {
        (
            self.cache.clone(),
            self.internal_cache.clone(),
            self.children_cache.clone(),
        )
    }

    pub(super) fn snapshot_internals(&self) -> InternalCache {
        self.internal_cache.clone()
    }

    pub(super) fn slot_count(&self) -> u64 {
        self.meta.slot_count
    }

    pub(super) fn min_new_generation(&self) -> u64 {
        self.meta.min_new_generation
    }

    pub(super) fn free_count(&self) -> u64 {
        self.meta.free_count
    }

    pub(super) fn arena(&self) -> u64 {
        self.meta.arena
    }

    pub(super) fn cached_slot(&self, slot: u64) -> Option<Option<DiskSlot>> {
        if slot >= self.meta.slot_count {
            return Some(None);
        }
        if let Some(&(entry, _)) = self.meta.roots.get(&slot) {
            return Some(Some(entry));
        }
        self.cache.slot(slot).map(Some)
    }

    pub(super) fn insert_loaded_leaf(
        &mut self,
        ctx: IndexContext,
        group: u64,
        leaf: [DiskSlot; SLOTS_PER_LEAF],
        internals: &InternalCache,
    ) {
        if self.meta.ctx == ctx {
            self.cache.insert(group, leaf);
            self.internal_cache.merge(internals);
        }
    }

    pub(super) fn cached_children(&self, page: PageRef) -> Option<Vec<PageRef>> {
        if let Some(children) = self
            .meta
            .roots
            .get(&page.slot())
            .and_then(|(_, children)| children.as_deref())
        {
            return Some(children.to_vec());
        }
        if let Some(children) = self.children_cache.get(page.slot(), page.generation()) {
            return Some(children.to_vec());
        }
        if let Some(Some(entry)) = self.cached_slot(page.slot())
            && (!entry.live || entry.child_count == 0)
        {
            return Some(Vec::new());
        }
        None
    }

    pub(super) fn insert_loaded_children(
        &mut self,
        ctx: IndexContext,
        page: PageRef,
        children: Vec<PageRef>,
    ) {
        if self.meta.ctx == ctx {
            self.children_cache
                .insert(page.slot(), page.generation(), children);
        }
    }

    pub(super) fn slot(&mut self, media: &dyn Media, slot: u64) -> Result<Option<DiskSlot>, Error> {
        if slot >= self.meta.slot_count {
            return Ok(None);
        }
        if let Some(&(entry, _)) = self.meta.roots.get(&slot) {
            return Ok(Some(entry));
        }
        let per_leaf = usize_to_u64(SLOTS_PER_LEAF);
        let group = slot / per_leaf;
        let index = usize::try_from(slot % per_leaf).unwrap_or(0);
        if let Some(entries) = self.cache.get(group) {
            return Ok(entries.get(index).copied());
        }
        let leaf = self
            .meta
            .load_leaf_cached(media, group, &mut self.internal_cache)?;
        self.cache.insert(group, leaf);
        Ok(leaf.get(index).copied())
    }

    pub(super) fn for_each_slot(
        &self,
        media: &dyn Media,
        visit: impl FnMut(u64, DiskSlot) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.meta.for_each_slot(media, visit)
    }
}
