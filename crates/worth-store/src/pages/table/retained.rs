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

use worth_id::HomeId;

use super::PageTable;
use crate::pages::disk_index::DiskIndex;
use crate::pages::index_wire::IndexContext;
use crate::pages::{blocks_name, children_name, index_generation};
use crate::{Error, Media};

#[derive(Default)]
pub(super) struct RetainedIndexes {
    indexes: Vec<DiskIndex>,
    /// Free slots one of `indexes` reads, as the free list held them.
    withheld: BTreeMap<u64, (u64, bool)>,
}

impl RetainedIndexes {
    /// Whether a retained index names `slot` as live.
    pub(super) fn reads(&mut self, media: &dyn Media, slot: u64) -> Result<bool, Error> {
        for disk in &mut self.indexes {
            if disk.slot(media, slot)?.is_some_and(|entry| entry.live) {
                return Ok(true);
            }
        }
        Ok(false)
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
    ) -> (Vec<String>, Result<(), Error>) {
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
        for arena in dead_arenas {
            if !live_arenas.contains(&arena) {
                released.push(blocks_name(arena));
                released.push(children_name(arena));
            }
        }
        if !released.is_empty() {
            let withheld = std::mem::take(&mut self.retained.withheld);
            self.readmit(withheld);
        }
        (released, checked)
    }

    /// Adopts the replaced indexes an open found readers still sharing.
    pub(in crate::pages) fn retain(
        &mut self,
        media: &dyn Media,
        home: HomeId,
        shared: Vec<String>,
    ) -> Result<(), Error> {
        for name in shared {
            let id = index_generation(&name)
                .ok_or_else(|| Error::corrupt(&name, 0, "a page index without a generation"))?;
            let ctx = IndexContext::new(home, id);
            let (disk, _) = DiskIndex::open(media, name, ctx, &[])?;
            self.retained.indexes.push(disk);
        }
        Ok(())
    }

    /// The end of the slots file once the table is cut to `slots`.
    pub(in crate::pages) fn readable_end(&self, slots: u64) -> u64 {
        slots.max(self.retained.slot_count())
    }
}
