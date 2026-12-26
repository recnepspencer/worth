//! Slot allocation: the lowest admitted free slot no snapshot reader still
//! reads, or one past the end. Never performs media I/O while holding the page
//! mutex: missing disk blocks or unscanned free slots return an off-lock step.

use std::collections::BTreeMap;

use worth_id::usize_to_u64;

use super::retained::RetainedRead;
use super::{admit_free, LivePage, PageTable, Slot};
use crate::kernel::ReuseBarrier;
use crate::pages::disk_index::DiskMeta;
use crate::pages::index_cache::InternalCache;
use crate::pages::index_wire::{IndexContext, SLOTS_PER_LEAF};
use crate::{Error, PageRef};

/// Result of one pure-memory allocation attempt under the page mutex.
pub(in crate::pages) enum AllocateStep {
    Done(PageRef),
    RefillFree(DiskMeta),
    LoadMainLeaf {
        meta: DiskMeta,
        internals: InternalCache,
        group: u64,
    },
    LoadRetainedLeaf {
        index: usize,
        meta: DiskMeta,
        internals: InternalCache,
        group: u64,
    },
}

impl PageTable {
    /// Allocates the lowest admitted free slot (or extends `slot_count`) purely
    /// in memory, or returns the exact off-lock disk load required first.
    pub(in crate::pages) fn try_allocate(
        &mut self,
        len: u32,
        children: &[PageRef],
    ) -> Result<AllocateStep, Error> {
        let (slot, generation) = loop {
            if self.free.is_empty() && self.has_unscanned_disk_free {
                if let Some(disk) = &self.disk {
                    return Ok(AllocateStep::RefillFree(disk.snapshot_meta()));
                }
                self.has_unscanned_disk_free = false;
            }
            let Some((&slot, &(prev, verified))) = self.free.first_key_value() else {
                let slot = self.slot_count;
                let held = match self.retained.reads_cached(slot) {
                    RetainedRead::Known(held) => held,
                    RetainedRead::Miss {
                        index,
                        meta,
                        internals,
                        group,
                    } => {
                        return Ok(AllocateStep::LoadRetainedLeaf {
                            index,
                            meta,
                            internals,
                            group,
                        });
                    }
                };
                self.slot_count = self.slot_count.checked_add(1).ok_or(Error::Exhausted)?;
                if !held {
                    break (slot, self.min_new_generation);
                }
                let generation = self.min_new_generation.saturating_sub(1);
                self.record_overlay(slot, Slot::Free { generation });
                self.retained.withhold(slot, (generation, true));
                continue;
            };
            let held = match self.retained.reads_cached(slot) {
                RetainedRead::Known(held) => held,
                RetainedRead::Miss {
                    index,
                    meta,
                    internals,
                    group,
                } => {
                    return Ok(AllocateStep::LoadRetainedLeaf {
                        index,
                        meta,
                        internals,
                        group,
                    });
                }
            };
            if held {
                self.free.remove(&slot);
                self.retained.withhold(slot, (prev, verified));
                continue;
            }
            let next = prev.checked_add(1).ok_or(Error::Exhausted)?;
            if !verified {
                match self.verify_free_cached(slot, prev)? {
                    Some(()) => {}
                    None => {
                        let Some(disk) = &self.disk else {
                            return Err(Error::corrupt(
                                "pages/index",
                                slot,
                                "free slot without index",
                            ));
                        };
                        return Ok(AllocateStep::LoadMainLeaf {
                            meta: disk.snapshot_meta(),
                            internals: disk.snapshot_internals(),
                            group: slot / usize_to_u64(SLOTS_PER_LEAF),
                        });
                    }
                }
            }
            self.free.remove(&slot);
            break (slot, next);
        };
        let live = LivePage {
            generation,
            len,
            children: children.to_vec(),
            on_media: false,
        };
        self.record_overlay(slot, Slot::Live(live));
        Ok(AllocateStep::Done(PageRef::new(slot, generation)))
    }

    /// Applies an off-lock free-slot scan if the published disk index still
    /// matches `ctx`.
    pub(in crate::pages) fn apply_free_refill(
        &mut self,
        ctx: IndexContext,
        scanned: Vec<(u64, u64)>,
    ) {
        if self.disk.as_ref().is_none_or(|d| d.meta.ctx != ctx) {
            return;
        }
        let barrier = ReuseBarrier::CompletedRetirement;
        for (slot, generation) in scanned {
            if !self.overlay.contains_key(&slot) && admit_free(slot, generation, &[], barrier) {
                self.free.insert(slot, (generation, true));
            }
        }
        self.has_unscanned_disk_free = false;
    }

    /// Undoes an allocation whose frame never entered the cache.
    pub(in crate::pages) fn release_unwritten(&mut self, page: PageRef) {
        let generation = page.generation();
        self.record_overlay(page.slot(), Slot::Free { generation });
        if generation < u64::MAX {
            self.free.insert(page.slot(), (generation, true));
        }
    }

    /// Slots a released index no longer withholds may be allocated again.
    pub(super) fn readmit(&mut self, slots: BTreeMap<u64, (u64, bool)>) {
        self.free.extend(slots);
    }

    fn verify_free_cached(&self, slot: u64, expected_gen: u64) -> Result<Option<()>, Error> {
        if let Some((_, state)) = self.overlay.get(&slot) {
            return match state {
                Slot::Free { generation } if *generation == expected_gen => Ok(Some(())),
                Slot::Free { .. } | Slot::Live(_) | Slot::Retired { .. } => {
                    Err(Error::corrupt("pages/index", slot, "free slot conflict"))
                }
            };
        }
        let disk = self
            .disk
            .as_ref()
            .ok_or_else(|| Error::corrupt("pages/index", slot, "free slot without index"))?;
        let Some(opt) = disk.cached_slot(slot) else {
            return Ok(None);
        };
        match opt {
            Some(e) if !e.live && e.generation == expected_gen => Ok(Some(())),
            Some(_) | None => Err(Error::corrupt(&disk.name, slot, "free hint mismatch")),
        }
    }
}
