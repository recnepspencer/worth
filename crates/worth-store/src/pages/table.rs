//! The page table: which slots hold which live page, at which generation.
//!
//! A slot moves `Free -> Live -> Retired -> Free`. A retired slot returns to
//! the allocator only once a durable checkpoint has forgotten it and the
//! verified generation guard admits it, and every allocation of a slot takes
//! a generation strictly above the last one, so a stale [`PageRef`] can never
//! read a newer page's bytes.

use std::collections::BTreeSet;

use worth_id::usize_to_u64;

use crate::cache::identity;
use crate::kernel::{can_admit_for_reuse, GuardRange, ReuseBarrier};
use crate::little_endian::{LeReader, LeWriter};
use crate::{Error, PageRef};

#[derive(Clone, Debug)]
pub(crate) struct LivePage {
    pub(crate) generation: u64,
    pub(crate) len: u32,
    pub(crate) crc: u32,
    pub(crate) children: Vec<PageRef>,
    pub(crate) on_media: bool,
}

#[derive(Clone, Debug)]
enum Slot {
    Free { generation: u64 },
    Live(LivePage),
    Retired { generation: u64 },
}

#[derive(Default)]
pub(crate) struct PageTable {
    slots: Vec<Slot>,
    free: BTreeSet<u64>,
    retired: Vec<u64>,
}

const INDEX_MAGIC: &[u8; 8] = b"WRSTPIX1";

impl PageTable {
    /// The live page `page` names, refusing stale and missing references.
    pub(crate) fn live(&self, page: PageRef) -> Result<&LivePage, Error> {
        let missing = Error::PageMissing {
            slot: page.slot(),
            generation: page.generation(),
        };
        let slot = usize::try_from(page.slot())
            .ok()
            .and_then(|at| self.slots.get(at));
        match slot {
            Some(Slot::Live(live)) if live.generation == page.generation() => Ok(live),
            Some(Slot::Live(live)) => Err(Error::StaleGeneration {
                slot: page.slot(),
                presented: page.generation(),
                current: live.generation,
            }),
            Some(Slot::Free { generation } | Slot::Retired { generation })
                if *generation != page.generation() =>
            {
                Err(Error::StaleGeneration {
                    slot: page.slot(),
                    presented: page.generation(),
                    current: *generation,
                })
            }
            _ => Err(missing),
        }
    }

    pub(crate) fn live_mut(&mut self, slot: u64) -> Option<&mut LivePage> {
        match position(slot).and_then(|at| self.slots.get_mut(at)) {
            Some(Slot::Live(live)) => Some(live),
            Some(Slot::Free { .. } | Slot::Retired { .. }) | None => None,
        }
    }

    /// Allocates the lowest admitted free slot (or a new one) at a fresh generation.
    pub(crate) fn allocate(&mut self, len: u32, crc: u32, children: Vec<PageRef>) -> PageRef {
        // Only free slots are ever admitted to `free`; were one not, the
        // allocation would take a new slot rather than overwrite it.
        let reused = self.free.pop_first().and_then(|slot| {
            match position(slot).and_then(|at| self.slots.get(at)) {
                Some(Slot::Free { generation }) => Some((slot, generation + 1)),
                Some(Slot::Live(_) | Slot::Retired { .. }) | None => None,
            }
        });
        let (slot, generation) = reused.unwrap_or((usize_to_u64(self.slots.len()), 1));
        let live = Slot::Live(LivePage {
            generation,
            len,
            crc,
            children,
            on_media: false,
        });
        match position(slot).and_then(|at| self.slots.get_mut(at)) {
            Some(entry) => *entry = live,
            None => self.slots.push(live),
        }
        PageRef::new(slot, generation)
    }

    /// Undoes an allocation whose frame never made it into the cache.
    pub(crate) fn release_unwritten(&mut self, page: PageRef) {
        if let Some(entry) = position(page.slot()).and_then(|at| self.slots.get_mut(at)) {
            *entry = Slot::Free {
                generation: page.generation(),
            };
            self.free.insert(page.slot());
        }
    }

    /// Takes a live slot out of service until a durable checkpoint forgets it.
    pub(crate) fn retire(&mut self, slot: u64) {
        let Some(entry) = position(slot).and_then(|at| self.slots.get_mut(at)) else {
            return;
        };
        if let Slot::Live(live) = entry {
            let generation = live.generation;
            *entry = Slot::Retired { generation };
            self.retired.push(slot);
        }
    }

    /// Returns retired slots to the allocator once a durable checkpoint no
    /// longer references them, through the verified generation guard.
    pub(crate) fn admit_retired(&mut self, barrier: ReuseBarrier, writing: &[GuardRange]) -> usize {
        let mut admitted = 0;
        for slot in std::mem::take(&mut self.retired) {
            let Some(entry) = position(slot).and_then(|at| self.slots.get_mut(at)) else {
                continue;
            };
            let Slot::Retired { generation } = *entry else {
                continue;
            };
            let seen = identity(slot, generation);
            let next = generation.saturating_add(1);
            if can_admit_for_reuse(seen.range, writing, barrier, &[seen], next) {
                *entry = Slot::Free { generation };
                self.free.insert(slot);
                admitted += 1;
            } else {
                self.retired.push(slot);
            }
        }
        admitted
    }

    pub(crate) fn live_slots(&self) -> impl Iterator<Item = (u64, &LivePage)> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(slot, state)| match state {
                Slot::Live(live) => Some((usize_to_u64(slot), live)),
                Slot::Free { .. } | Slot::Retired { .. } => None,
            })
    }

    pub(crate) fn len(&self) -> usize {
        self.slots.len()
    }

    /// The durable index: retired slots, and the live `retiring` slots the
    /// checkpoint publishing this index no longer references, are written as
    /// free.
    pub(crate) fn encode_index(&self, retiring: &BTreeSet<u64>) -> Result<Vec<u8>, Error> {
        let mut writer = LeWriter::with_capacity(16 + 24 * self.slots.len());
        writer
            .bytes(INDEX_MAGIC)
            .u64(usize_to_u64(self.slots.len()));
        for (at, slot) in self.slots.iter().enumerate() {
            match slot {
                Slot::Free { generation } | Slot::Retired { generation } => {
                    writer.u8(0).u64(*generation);
                }
                Slot::Live(live) if retiring.contains(&usize_to_u64(at)) => {
                    writer.u8(0).u64(live.generation);
                }
                Slot::Live(live) => {
                    writer
                        .u8(1)
                        .u64(live.generation)
                        .u32(live.len)
                        .u32(live.crc);
                    writer.count(live.children.len())?;
                    for child in &live.children {
                        writer.bytes(&child.to_bytes());
                    }
                }
            }
        }
        Ok(writer.finish_with_crc())
    }

    /// The table a durable index describes; its free slots are admitted at once.
    pub(crate) fn decode_index(name: &str, bytes: &[u8]) -> Result<Self, Error> {
        let mut reader = LeReader::checked(name, bytes)?;
        reader.expect(INDEX_MAGIC, "not a WRSTPIX1 page index")?;
        let count = reader.u64()?;
        if count > usize_to_u64(bytes.len()) / 9 {
            return Err(Error::corrupt(name, 8, "slot count exceeds the index"));
        }
        let mut table = Self::default();
        for slot in 0..count {
            let tag = reader.u8()?;
            let generation = reader.u64()?;
            match tag {
                0 => {
                    table.slots.push(Slot::Retired { generation });
                    table.retired.push(slot);
                }
                1 => {
                    let (len, crc) = (reader.u32()?, reader.u32()?);
                    let children_count = reader.count(16)?;
                    let mut children = Vec::with_capacity(children_count);
                    for _ in 0..children_count {
                        children.push(PageRef::from_bytes(reader.array()?));
                    }
                    table.slots.push(Slot::Live(LivePage {
                        generation,
                        len,
                        crc,
                        children,
                        on_media: true,
                    }));
                }
                _ => return Err(Error::corrupt(name, 16, "unknown slot state")),
            }
        }
        reader.end()?;
        table.admit_retired(ReuseBarrier::CompletedRetirement, &[]);
        Ok(table)
    }
}

/// The `slots` position of a page slot; one past the address space names
/// no slot.
fn position(slot: u64) -> Option<usize> {
    usize::try_from(slot).ok()
}
