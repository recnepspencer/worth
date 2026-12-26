//! The page table: lazy `WRSTPIX3` copy-on-write paged index plus an in-memory
//! mutation overlay, with Verus-guarded slot reuse and safe tail trimming.

mod allocation;
mod retained;

use std::collections::BTreeMap;

use worth_id::{usize_to_u64, HomeId};

pub(super) use allocation::AllocateStep;

use crate::cache::identity;
use crate::kernel::{can_admit_for_reuse, GuardRange, ReuseBarrier};
use crate::pages::disk_index::{DiskIndex, DiskMeta};
use crate::pages::index_cache::{BlockCache, ChildrenCache, InternalCache};
use crate::pages::index_wire::{DiskSlot, IndexContext, MAX_INLINE_FREE_HINTS, SLOTS_PER_LEAF};
use crate::{Error, Media, PageRef};
use retained::RetainedIndexes;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LiveMeta {
    pub(crate) generation: u64,
    pub(crate) len: u32,
    pub(crate) on_media: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct LivePage {
    pub(crate) generation: u64,
    pub(crate) len: u32,
    pub(crate) children: Vec<PageRef>,
    pub(crate) on_media: bool,
}

#[derive(Clone, Debug)]
pub(super) enum Slot {
    Free { generation: u64 },
    Live(LivePage),
    Retired { generation: u64 },
}

/// Prepared durable index waiting for manifest publication.
pub(super) struct PublishedIndex {
    pub(super) disk: DiskIndex,
    pub(super) snapshot_seq: u64,
    pub(super) retiring_gens: Vec<(u64, u64)>,
    pub(super) trimmed_slots: Vec<(u64, u64)>,
}

pub(crate) struct PageTable {
    disk: Option<DiskIndex>,
    slot_count: u64,
    min_new_generation: u64,
    overlay: BTreeMap<u64, (u64, Slot)>,
    seq: u64,
    free: BTreeMap<u64, (u64, bool)>,
    has_unscanned_disk_free: bool,
    retained: RetainedIndexes,
}

impl Default for PageTable {
    fn default() -> Self {
        Self {
            disk: None,
            slot_count: 0,
            min_new_generation: 1,
            overlay: BTreeMap::new(),
            seq: 0,
            free: BTreeMap::new(),
            has_unscanned_disk_free: false,
            retained: RetainedIndexes::default(),
        }
    }
}

impl PageTable {
    /// Opens a durable `WRSTPIX3` index root lazily with a single `<= 4 KiB` read.
    pub(crate) fn arena(&self) -> Option<u64> {
        self.disk.as_ref().map(DiskIndex::arena).filter(|&a| a != 0)
    }

    pub(crate) fn open_index(
        media: &dyn Media,
        name: String,
        home: HomeId,
        index_id: u64,
        expected_roots: &[PageRef],
    ) -> Result<Self, Error> {
        let ctx = IndexContext::new(home, index_id);
        let (disk, free_hints) = DiskIndex::open(media, name, ctx, expected_roots)?;
        let (slot_count, min_new_generation) = (disk.slot_count(), disk.min_new_generation());
        let has_unscanned_disk_free = disk.free_count() > worth_id::usize_to_u64(free_hints.len());
        let mut free = BTreeMap::new();
        for (slot, generation) in free_hints {
            if admit_free(slot, generation, &[], ReuseBarrier::CompletedRetirement) {
                free.insert(slot, (generation, false));
            }
        }
        Ok(Self {
            disk: Some(disk),
            slot_count,
            min_new_generation,
            free,
            has_unscanned_disk_free,
            ..Self::default()
        })
    }

    pub(super) fn slot_count(&self) -> u64 {
        self.slot_count
    }

    pub(super) fn min_new_generation(&self) -> u64 {
        self.min_new_generation
    }

    pub(super) fn seq(&self) -> u64 {
        self.seq
    }

    pub(super) fn overlay(&self) -> &BTreeMap<u64, (u64, Slot)> {
        &self.overlay
    }

    pub(super) fn disk_meta(&self) -> Option<DiskMeta> {
        self.disk.as_ref().map(DiskIndex::snapshot_meta)
    }

    pub(super) fn disk_ctx(&self) -> Option<IndexContext> {
        self.disk.as_ref().map(|disk| disk.meta.ctx)
    }

    pub(super) fn disk_caches(&self) -> (BlockCache, InternalCache, ChildrenCache) {
        self.disk.as_ref().map_or_else(
            || {
                (
                    BlockCache::default(),
                    InternalCache::default(),
                    ChildrenCache::default(),
                )
            },
            DiskIndex::snapshot_caches,
        )
    }

    pub(super) fn free_hints(&self) -> Vec<(u64, u64)> {
        self.free
            .iter()
            .filter(|&(_, &(generation, _))| generation < u64::MAX)
            .take(MAX_INLINE_FREE_HINTS)
            .map(|(&slot, &(generation, _))| (slot, generation))
            .collect()
    }

    /// Checks whether `page` is live using overlay, global cache, or caller-loaded
    /// off-lock leaf blocks. Returns `None` only on a leaf-block miss.
    pub(super) fn live_in_memory(
        &self,
        page: PageRef,
        local_leaves: &BTreeMap<u64, [DiskSlot; SLOTS_PER_LEAF]>,
    ) -> Option<Result<LiveMeta, Error>> {
        if let Some(result) = self.live_cached(page) {
            return Some(result);
        }
        let per_leaf = usize_to_u64(SLOTS_PER_LEAF);
        let group = page.slot() / per_leaf;
        let idx = usize::try_from(page.slot() % per_leaf).unwrap_or(0);
        let leaf = local_leaves.get(&group)?;
        Some(eval_disk_live(page, leaf.get(idx).copied()))
    }

    pub(super) fn cache_retained_leaf(
        &mut self,
        index: usize,
        ctx: IndexContext,
        group: u64,
        leaf: [DiskSlot; SLOTS_PER_LEAF],
        internals: &InternalCache,
    ) {
        self.retained
            .cache_loaded_leaf(index, ctx, group, leaf, internals);
    }

    /// Checks whether `page` is live using only in-memory overlay and caches.
    /// Returns `None` on a cold disk leaf-block cache miss so callers can load
    /// the CoW block outside the page mutex.
    pub(super) fn live_cached(&self, page: PageRef) -> Option<Result<LiveMeta, Error>> {
        if let Some((_, slot)) = self.overlay.get(&page.slot()) {
            return Some(eval_overlay_live(page, slot));
        }
        let Some(disk) = &self.disk else {
            return Some(Err(page_missing(page)));
        };
        let entry = disk.cached_slot(page.slot())?;
        Some(eval_disk_live(page, entry))
    }

    pub(super) fn disk_load_plan(&self) -> Option<(DiskMeta, InternalCache)> {
        self.disk
            .as_ref()
            .map(|disk| (disk.snapshot_meta(), disk.snapshot_internals()))
    }

    pub(super) fn cache_loaded_leaf(
        &mut self,
        ctx: IndexContext,
        group: u64,
        leaf: [DiskSlot; SLOTS_PER_LEAF],
        internals: &InternalCache,
    ) {
        if let Some(disk) = &mut self.disk {
            disk.insert_loaded_leaf(ctx, group, leaf, internals);
        }
    }

    pub(super) fn cached_children(&self, page: PageRef) -> Option<Vec<PageRef>> {
        if let Some((_, Slot::Live(live))) = self.overlay.get(&page.slot()) {
            return Some(live.children.clone());
        }
        self.disk
            .as_ref()
            .and_then(|disk| disk.cached_children(page))
    }

    pub(super) fn disk_children_plan(&self, page: PageRef) -> Option<(DiskMeta, DiskSlot)> {
        let disk = self.disk.as_ref()?;
        let entry = disk.cached_slot(page.slot())??;
        Some((disk.snapshot_meta(), entry))
    }

    pub(super) fn cache_loaded_children(
        &mut self,
        ctx: IndexContext,
        page: PageRef,
        children: Vec<PageRef>,
    ) {
        if let Some(disk) = &mut self.disk {
            disk.insert_loaded_children(ctx, page, children);
        }
    }

    pub(super) fn overlay_live_mut(&mut self, slot: u64) -> Option<&mut LivePage> {
        match self.overlay.get_mut(&slot) {
            Some((_, Slot::Live(live))) => Some(live),
            Some((_, Slot::Free { .. } | Slot::Retired { .. })) | None => None,
        }
    }

    /// Commits a published index, returning `Some(new_slot_count)` when safe to truncate.
    pub(super) fn commit_published(
        &mut self,
        published: PublishedIndex,
        barrier: ReuseBarrier,
        writing: &[GuardRange],
    ) -> Option<u64> {
        let new_slots = published.disk.slot_count();
        let snapshot_seq = published.snapshot_seq;
        let has_tail = self
            .overlay
            .range(new_slots..)
            .any(|(_, (seq, _))| *seq > snapshot_seq);
        self.overlay.retain(|_, (seq, _)| *seq > snapshot_seq);
        self.min_new_generation = self
            .min_new_generation
            .max(published.disk.min_new_generation());
        let new_free = published.disk.free_count();
        self.disk = Some(published.disk);
        self.has_unscanned_disk_free &= new_free != 0;
        for (slot, generation) in published.retiring_gens {
            let admitted = admit_free(slot, generation, writing, barrier);
            if slot < new_slots {
                if admitted {
                    self.free.insert(slot, (generation, true));
                } else {
                    self.record_overlay(slot, Slot::Retired { generation });
                }
            } else if has_tail && !self.overlay.contains_key(&slot) {
                if admitted {
                    self.record_overlay(slot, Slot::Free { generation });
                    self.free.insert(slot, (generation, true));
                } else {
                    self.record_overlay(slot, Slot::Retired { generation });
                }
            }
        }
        if has_tail {
            for (slot, generation) in published.trimmed_slots {
                if !self.overlay.contains_key(&slot) {
                    self.record_overlay(slot, Slot::Free { generation });
                    if admit_free(slot, generation, writing, barrier) {
                        self.free.insert(slot, (generation, true));
                    }
                }
            }
            let kept = |slot: u64| slot < new_slots || self.overlay.contains_key(&slot);
            self.free.retain(|&slot, _| kept(slot));
            self.retained.cut(kept);
            return None;
        }
        self.slot_count = new_slots;
        self.free.retain(|&slot, _| slot < new_slots);
        self.retained.cut(|slot| slot < new_slots);
        Some(new_slots)
    }

    fn record_overlay(&mut self, slot: u64, state: Slot) {
        self.seq += 1;
        self.overlay.insert(slot, (self.seq, state));
    }
}

fn page_missing(page: PageRef) -> Error {
    Error::PageMissing {
        slot: page.slot(),
        generation: page.generation(),
    }
}

fn eval_overlay_live(page: PageRef, slot: &Slot) -> Result<LiveMeta, Error> {
    match slot {
        Slot::Live(l) if l.generation == page.generation() => Ok(LiveMeta {
            generation: l.generation,
            len: l.len,
            on_media: l.on_media,
        }),
        Slot::Live(l) => Err(Error::StaleGeneration {
            slot: page.slot(),
            presented: page.generation(),
            current: l.generation,
        }),
        Slot::Free { generation: g } | Slot::Retired { generation: g }
            if *g != page.generation() =>
        {
            Err(Error::StaleGeneration {
                slot: page.slot(),
                presented: page.generation(),
                current: *g,
            })
        }
        Slot::Free { .. } | Slot::Retired { .. } => Err(page_missing(page)),
    }
}

fn eval_disk_live(page: PageRef, entry: Option<DiskSlot>) -> Result<LiveMeta, Error> {
    let Some(entry) = entry else {
        return Err(page_missing(page));
    };
    if entry.live && entry.generation == page.generation() {
        return Ok(LiveMeta {
            generation: entry.generation,
            len: entry.len,
            on_media: true,
        });
    }
    Err(if entry.live || entry.generation != page.generation() {
        Error::StaleGeneration {
            slot: page.slot(),
            presented: page.generation(),
            current: entry.generation,
        }
    } else {
        page_missing(page)
    })
}

fn admit_free(slot: u64, generation: u64, writing: &[GuardRange], barrier: ReuseBarrier) -> bool {
    let Some(next) = generation.checked_add(1) else {
        return false;
    };
    let seen = identity(slot, generation);
    can_admit_for_reuse(seen.range, writing, barrier, &[seen], next)
}
