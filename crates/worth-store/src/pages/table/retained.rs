//! Page indexes a checkpoint replaced while snapshot readers still held them.
//!
//! A reader in another process loads its index and slots lazily, so both
//! must outlive the checkpoint that replaces them. It shares its index file
//! for as long as it lives (see `SnapshotDirectory`). The writer keeps every
//! replaced index (and its CoW block/children arena) a reader shares, never
//! allocates a slot one of them names as live, and never cuts the slots file
//! below their ends. Checkpoints and opens delete the indexes and unreferenced
//! arenas readers have released.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::{usize_to_u64, HomeId};

use super::PageTable;
use crate::pages::disk_index::{DiskIndex, DiskMeta};
use crate::pages::index_cache::InternalCache;
use crate::pages::index_generation;
use crate::pages::index_wire::{DiskSlot, IndexContext, SLOTS_PER_LEAF};
use crate::{Error, Media};

#[derive(Default)]
pub(super) struct RetainedIndexes {
    indexes: Vec<DiskIndex>,
    /// Free slots one of `indexes` reads, as the free list held them.
    withheld: BTreeMap<u64, (u64, bool)>,
}

pub(super) enum RetainedRead {
    Known(bool),
    Miss {
        index: usize,
        meta: DiskMeta,
        internals: InternalCache,
        group: u64,
    },
}

impl RetainedIndexes {
    /// Whether a retained index names `slot` as live, using only in-memory
    /// caches. On a cache miss returns the index and leaf group to load off-lock.
    pub(super) fn reads_cached(&self, slot: u64) -> RetainedRead {
        for (index, disk) in self.indexes.iter().enumerate() {
            match disk.cached_slot(slot) {
                Some(Some(entry)) if entry.live => return RetainedRead::Known(true),
                Some(_) => {}
                None => {
                    let group = slot / usize_to_u64(SLOTS_PER_LEAF);
                    return RetainedRead::Miss {
                        index,
                        meta: disk.snapshot_meta(),
                        internals: disk.snapshot_internals(),
                        group,
                    };
                }
            }
        }
        RetainedRead::Known(false)
    }

    pub(super) fn cache_loaded_leaf(
        &mut self,
        index: usize,
        ctx: IndexContext,
        group: u64,
        leaf: [DiskSlot; SLOTS_PER_LEAF],
        internals: &InternalCache,
    ) {
        if let Some(disk) = self.indexes.get_mut(index) {
            disk.insert_loaded_leaf(ctx, group, leaf, internals);
        }
    }

    pub(super) fn withhold(&mut self, slot: u64, free: (u64, bool)) {
        self.withheld.insert(slot, free);
    }

    /// Forgets withheld slots the published index cut from its tail.
    pub(super) fn cut(&mut self, keep: impl Fn(u64) -> bool) {
        self.withheld.retain(|&slot, _| keep(slot));
    }

    fn slot_count(&self) -> u64 {
        let ends = self.indexes.iter().map(DiskIndex::slot_count);
        ends.max().unwrap_or(0)
    }
}

impl PageTable {
    /// The manifest names another index than `replaced`, this table's. Keeps
    /// it if a reader shares it, and answers the names of the index files and
    /// unreferenced CoW arena files no reader shares any more. A failed check
    /// keeps its index. The empty index names no page, so nothing has to outlive it.
    pub(in crate::pages) fn supersede(
        &mut self,
        media: &dyn Media,
        replaced: u64,
        new_arena: u64,
    ) -> (Vec<String>, Vec<u64>, Result<(), Error>) {
        if replaced != 0 {
            self.retained.indexes.extend(self.disk.take());
        }
        let (mut released, mut dead_arenas, mut checked) = (Vec::new(), BTreeSet::new(), Ok(()));
        self.retained.indexes.retain(|index| {
            let shared = match media.exclude_readers(&index.name) {
                Ok(excluded) => excluded.is_none(),
                Err(error) => {
                    checked = Err(error);
                    true
                }
            };
            if !shared {
                released.push(index.name.clone());
                if index.arena() != 0 {
                    dead_arenas.insert(index.arena());
                }
            }
            shared
        });
        let mut live_arenas = BTreeSet::new();
        if new_arena != 0 {
            live_arenas.insert(new_arena);
        }
        for index in &self.retained.indexes {
            if index.arena() != 0 {
                live_arenas.insert(index.arena());
            }
        }
        let retired_arenas: Vec<u64> = dead_arenas
            .into_iter()
            .filter(|arena| !live_arenas.contains(arena))
            .collect();
        if !released.is_empty() || !retired_arenas.is_empty() {
            let withheld = std::mem::take(&mut self.retained.withheld);
            self.readmit(withheld);
        }
        (released, retired_arenas, checked)
    }

    /// Adopts the replaced indexes an open found readers still sharing.
    pub(in crate::pages) fn retain(
        &mut self,
        media: &dyn Media,
        home: HomeId,
        shared: Vec<String>,
        envelope: crate::StorageBudgetEnvelope,
    ) -> Result<(), Error> {
        for name in shared {
            let id = index_generation(&name)
                .ok_or_else(|| Error::corrupt(&name, 0, "a page index without a generation"))?;
            let ctx = IndexContext::new(home, id);
            let (disk, _) = DiskIndex::open(media, name, ctx, &[], envelope)?;
            self.retained.indexes.push(disk);
        }
        Ok(())
    }

    /// The end of the slots file once the table is cut to `slots`.
    pub(in crate::pages) fn readable_end(&self, slots: u64) -> u64 {
        slots.max(self.retained.slot_count())
    }
}
