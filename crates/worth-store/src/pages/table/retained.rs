//! Page indexes a checkpoint replaced while snapshot readers still held them.
//!
//! A reader in another process loads its index and slots lazily, so both
//! must outlive the checkpoint that replaces them. It shares its index file
//! for as long as it lives (see `SnapshotDirectory`). The writer keeps every
//! replaced index a reader shares, never allocates a slot one of them names
//! as live, and never cuts the slots file below their ends. Checkpoints and
//! opens delete the indexes readers have released.

use std::collections::BTreeMap;

use worth_id::HomeId;

use super::PageTable;
use crate::pages::disk_index::DiskIndex;
use crate::pages::index_wire::IndexContext;
use crate::pages::{index_generation, index_name};
use crate::{Error, Media};

/// A replaced index; the empty generation zero names no slot.
struct RetainedIndex {
    name: String,
    disk: Option<DiskIndex>,
}

#[derive(Default)]
pub(super) struct RetainedIndexes {
    indexes: Vec<RetainedIndex>,
    /// Free slots one of `indexes` reads, as the free list held them.
    withheld: BTreeMap<u64, (u64, bool)>,
}

impl RetainedIndexes {
    /// Whether a retained index names `slot` as live.
    pub(super) fn reads(&mut self, media: &dyn Media, slot: u64) -> Result<bool, Error> {
        for disk in self.indexes.iter_mut().filter_map(|r| r.disk.as_mut()) {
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
        let ends = self.indexes.iter().filter_map(|r| r.disk.as_ref());
        ends.map(|disk| disk.slot_count).max().unwrap_or(0)
    }
}

impl PageTable {
    /// The manifest names another index than `replaced`, this table's. Keeps
    /// it if a reader shares it, and answers the names of the indexes no
    /// reader shares any more. A failed check keeps its index.
    pub(in crate::pages) fn supersede(
        &mut self,
        media: &dyn Media,
        replaced: u64,
    ) -> (Vec<String>, Result<(), Error>) {
        self.retained.indexes.push(RetainedIndex {
            name: index_name(replaced),
            disk: self.disk.take(),
        });
        let (mut released, mut checked) = (Vec::new(), Ok(()));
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
            }
            shared
        });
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
            let disk = match id {
                0 => None,
                id => {
                    let ctx = IndexContext::new(home, id);
                    Some(DiskIndex::open(media, name.clone(), ctx, &[])?.0)
                }
            };
            self.retained.indexes.push(RetainedIndex { name, disk });
        }
        Ok(())
    }

    /// The end of the slots file once the table is cut to `slots`.
    pub(in crate::pages) fn readable_end(&self, slots: u64) -> u64 {
        slots.max(self.retained.slot_count())
    }
}
