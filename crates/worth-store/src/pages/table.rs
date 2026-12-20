//! The page table: lazy `WRSTPIX2` on-disk index plus an in-memory mutation
//! overlay, with Verus-guarded slot reuse and safe tail trimming.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::HomeId;

use crate::cache::identity;
use crate::kernel::{can_admit_for_reuse, GuardRange, ReuseBarrier};
use crate::pages::disk_index::{ChildrenBuf, DiskIndex};
use crate::pages::index_encode::encode_table;
use crate::pages::index_wire::IndexContext;
use crate::{Error, Media, PageRef};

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
    retired: Vec<u64>,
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
            retired: Vec::new(),
        }
    }
}

impl PageTable {
    /// Opens a durable `WRSTPIX2` index lazily with a single `<= 4 KiB` read.
    pub(crate) fn open_index(
        media: &dyn Media,
        name: String,
        home: HomeId,
        index_id: u64,
        expected_roots: &[PageRef],
    ) -> Result<Self, Error> {
        let ctx = IndexContext::new(home, index_id);
        let (disk, free_hints) = DiskIndex::open(media, name, ctx, expected_roots)?;
        let (slot_count, min_new_generation) = (disk.slot_count, disk.min_new_generation);
        let has_unscanned_disk_free = disk.free_count > worth_id::usize_to_u64(free_hints.len());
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

    pub(super) fn open_children_buf(&self, media: &dyn Media) -> Result<ChildrenBuf, Error> {
        match &self.disk {
            Some(disk) => disk.open_children_buf(media),
            None => Ok(ChildrenBuf::empty()),
        }
    }

    /// Checks that `page` is live at its generation without reading children.
    pub(crate) fn live(&mut self, media: &dyn Media, page: PageRef) -> Result<LiveMeta, Error> {
        let missing = || Error::PageMissing {
            slot: page.slot(),
            generation: page.generation(),
        };
        let stale = |current| Error::StaleGeneration {
            slot: page.slot(),
            presented: page.generation(),
            current,
        };
        if let Some((_, slot)) = self.overlay.get(&page.slot()) {
            return match slot {
                Slot::Live(l) if l.generation == page.generation() => Ok(LiveMeta {
                    generation: l.generation,
                    len: l.len,
                    on_media: l.on_media,
                }),
                Slot::Live(l) => Err(stale(l.generation)),
                Slot::Free { generation: g } | Slot::Retired { generation: g }
                    if *g != page.generation() =>
                {
                    Err(stale(*g))
                }
                Slot::Free { .. } | Slot::Retired { .. } => Err(missing()),
            };
        }
        let Some(entry) = self
            .disk
            .as_mut()
            .and_then(|d| d.slot(media, page.slot()).transpose())
            .transpose()?
        else {
            return Err(missing());
        };
        if entry.live && entry.generation == page.generation() {
            return Ok(LiveMeta {
                generation: entry.generation,
                len: entry.len,
                on_media: true,
            });
        }
        Err(if entry.live || entry.generation != page.generation() {
            stale(entry.generation)
        } else {
            missing()
        })
    }

    pub(super) fn children(
        &mut self,
        media: &dyn Media,
        page: PageRef,
    ) -> Result<Vec<PageRef>, Error> {
        self.children_with_buf(media, &ChildrenBuf::empty(), page)
    }

    pub(super) fn children_with_buf(
        &mut self,
        media: &dyn Media,
        buf: &ChildrenBuf,
        page: PageRef,
    ) -> Result<Vec<PageRef>, Error> {
        self.live(media, page)?;
        if let Some((_, Slot::Live(live))) = self.overlay.get(&page.slot()) {
            return Ok(live.children.clone());
        }
        let missing = || Error::PageMissing {
            slot: page.slot(),
            generation: page.generation(),
        };
        let disk = self.disk.as_mut().ok_or_else(missing)?;
        if let Some(children) = disk.root_children(page.slot()) {
            return Ok(children.to_vec());
        }
        let entry = disk.slot(media, page.slot())?.ok_or_else(missing)?;
        buf.decode(disk, media, page.slot(), entry)
    }

    pub(super) fn overlay_live_mut(&mut self, slot: u64) -> Option<&mut LivePage> {
        match self.overlay.get_mut(&slot) {
            Some((_, Slot::Live(live))) => Some(live),
            Some((_, Slot::Free { .. } | Slot::Retired { .. })) | None => None,
        }
    }

    /// Allocates the lowest admitted free slot (or extends `slot_count`) at a
    /// generation strictly above any previously used generation for that slot.
    pub(super) fn allocate(
        &mut self,
        media: &dyn Media,
        len: u32,
        children: Vec<PageRef>,
    ) -> Result<PageRef, Error> {
        if self.free.is_empty() && self.has_unscanned_disk_free {
            self.refill_free_from_disk(media)?;
        }
        let (slot, generation) = match self.free.pop_first() {
            Some((slot, (prev, verified))) => {
                let next = prev.checked_add(1).ok_or(Error::Exhausted)?;
                if !verified {
                    self.verify_free_candidate(media, slot, prev)?;
                }
                (slot, next)
            }
            None => {
                let slot = self.slot_count;
                self.slot_count = self.slot_count.checked_add(1).ok_or(Error::Exhausted)?;
                (slot, self.min_new_generation)
            }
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
    pub(super) fn release_unwritten(&mut self, page: PageRef) {
        let generation = page.generation();
        self.record_overlay(page.slot(), Slot::Free { generation });
        if generation < u64::MAX {
            self.free.insert(page.slot(), (generation, true));
        }
    }

    /// Streams every live slot `(slot, generation)` in ascending order.
    pub(super) fn for_each_live_slot(
        &self,
        media: &dyn Media,
        mut visit: impl FnMut(u64, u64) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let disk_slots = self.disk.as_ref().map_or(0, |d| d.slot_count);
        if let Some(disk) = &self.disk {
            disk.for_each_slot(media, |slot, entry| match self.overlay.get(&slot) {
                Some((_, Slot::Live(live))) => visit(slot, live.generation),
                Some((_, Slot::Free { .. } | Slot::Retired { .. })) => Ok(()),
                None if entry.live => visit(slot, entry.generation),
                None => Ok(()),
            })?;
        }
        for (&slot, (_, state)) in self.overlay.range(disk_slots..) {
            if let Slot::Live(live) = state {
                visit(slot, live.generation)?;
            }
        }
        Ok(())
    }

    /// Encodes a new `WRSTPIX2` index, trimming trailing free/retiring slots
    /// and advancing `min_new_generation` above every trimmed generation.
    pub(super) fn encode_index(
        &self,
        media: &dyn Media,
        buf: &ChildrenBuf,
        name: String,
        ctx: IndexContext,
        roots: &[PageRef],
        retiring: &BTreeSet<u64>,
    ) -> Result<(Vec<u8>, PublishedIndex), Error> {
        let meta = (self.slot_count, self.min_new_generation, self.seq);
        encode_table(
            self.disk.as_ref(),
            &self.overlay,
            meta,
            (media, buf),
            (name, ctx, roots, retiring),
        )
    }

    /// Commits a published index, returning `Some(new_slot_count)` when safe to truncate.
    pub(super) fn commit_published(
        &mut self,
        published: PublishedIndex,
        barrier: ReuseBarrier,
        writing: &[GuardRange],
    ) -> Option<u64> {
        let new_slots = published.disk.slot_count;
        let snapshot_seq = published.snapshot_seq;
        let has_tail = self
            .overlay
            .range(new_slots..)
            .any(|(_, (seq, _))| *seq > snapshot_seq);
        self.overlay.retain(|_, (seq, _)| *seq > snapshot_seq);
        self.min_new_generation = self
            .min_new_generation
            .max(published.disk.min_new_generation);
        let new_free = published.disk.free_count;
        self.disk = Some(published.disk);
        self.has_unscanned_disk_free &= new_free != 0;
        for (slot, generation) in published.retiring_gens {
            let admitted = admit_free(slot, generation, writing, barrier);
            if slot < new_slots {
                if admitted {
                    self.free.insert(slot, (generation, true));
                } else {
                    self.record_retired(slot, generation);
                }
            } else if has_tail && !self.overlay.contains_key(&slot) {
                if admitted {
                    self.record_overlay(slot, Slot::Free { generation });
                    self.free.insert(slot, (generation, true));
                } else {
                    self.record_retired(slot, generation);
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
            self.free
                .retain(|&slot, _| slot < new_slots || self.overlay.contains_key(&slot));
            return None;
        }
        self.slot_count = new_slots;
        self.free.retain(|&slot, _| slot < new_slots);
        Some(new_slots)
    }

    fn record_overlay(&mut self, slot: u64, state: Slot) {
        self.seq += 1;
        self.overlay.insert(slot, (self.seq, state));
    }

    fn record_retired(&mut self, slot: u64, generation: u64) {
        self.record_overlay(slot, Slot::Retired { generation });
        self.retired.push(slot);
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

fn admit_free(slot: u64, generation: u64, writing: &[GuardRange], barrier: ReuseBarrier) -> bool {
    let Some(next) = generation.checked_add(1) else {
        return false;
    };
    let seen = identity(slot, generation);
    can_admit_for_reuse(seen.range, writing, barrier, &[seen], next)
}
