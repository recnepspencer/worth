//! Slot allocation: the lowest admitted free slot no snapshot reader still
//! reads, or one past the end.

use std::collections::BTreeMap;

use super::{admit_free, LivePage, PageTable, Slot};
use crate::kernel::ReuseBarrier;
use crate::{Error, Media, PageRef};

impl PageTable {
    /// Allocates the lowest admitted free slot (or extends `slot_count`) at a
    /// generation strictly above any previously used generation for that slot.
    pub(in crate::pages) fn allocate(
        &mut self,
        media: &dyn Media,
        len: u32,
        children: Vec<PageRef>,
    ) -> Result<PageRef, Error> {
        let (slot, generation) = loop {
            if self.free.is_empty() && self.has_unscanned_disk_free {
                self.refill_free_from_disk(media)?;
            }
            let Some((&slot, &(prev, verified))) = self.free.first_key_value() else {
                let slot = self.slot_count;
                let held = self.retained.reads(media, slot)?;
                self.slot_count = self.slot_count.checked_add(1).ok_or(Error::Exhausted)?;
                if !held {
                    break (slot, self.min_new_generation);
                }
                // The published index cut this slot from its tail, but a
                // retained one reads it: list it free, for a later release.
                let generation = self.min_new_generation.saturating_sub(1);
                self.record_overlay(slot, Slot::Free { generation });
                self.retained.withhold(slot, (generation, true));
                continue;
            };
            let held = self.retained.reads(media, slot)?;
            self.free.remove(&slot);
            if held {
                self.retained.withhold(slot, (prev, verified));
                continue;
            }
            let next = prev.checked_add(1).ok_or(Error::Exhausted)?;
            if !verified {
                self.verify_free_candidate(media, slot, prev)?;
            }
            break (slot, next);
        };
        let live = LivePage {
            generation,
            len,
            children,
            on_media: false,
        };
        self.record_overlay(slot, Slot::Live(live));
        Ok(PageRef::new(slot, generation))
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

    fn verify_free_candidate(
        &mut self,
        media: &dyn Media,
        slot: u64,
        expected_gen: u64,
    ) -> Result<(), Error> {
        if let Some((_, state)) = self.overlay.get(&slot) {
            return match state {
                Slot::Free { generation } if *generation == expected_gen => Ok(()),
                Slot::Free { .. } | Slot::Live(_) | Slot::Retired { .. } => {
                    Err(Error::corrupt("pages/index", slot, "free slot conflict"))
                }
            };
        }
        let disk = self
            .disk
            .as_mut()
            .ok_or_else(|| Error::corrupt("pages/index", slot, "free slot without index"))?;
        match disk.slot(media, slot)? {
            Some(e) if !e.live && e.generation == expected_gen => Ok(()),
            Some(_) | None => Err(Error::corrupt(&disk.name, slot, "free hint mismatch")),
        }
    }

    fn refill_free_from_disk(&mut self, media: &dyn Media) -> Result<(), Error> {
        if let Some(disk) = &self.disk {
            let b = ReuseBarrier::CompletedRetirement;
            disk.for_each_slot(media, |slot, entry| {
                if !entry.live
                    && !self.overlay.contains_key(&slot)
                    && admit_free(slot, entry.generation, &[], b)
                {
                    self.free.insert(slot, (entry.generation, true));
                }
                Ok(())
            })?;
        }
        self.has_unscanned_disk_free = false;
        Ok(())
    }
}
