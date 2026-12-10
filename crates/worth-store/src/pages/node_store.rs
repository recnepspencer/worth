//! `PagedNodeStore`: tree nodes as checksummed pages behind the frame cache.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};

use worth_id::{u32_to_usize, usize_to_u64, HomeId};

use crate::cache::FrameKey;
use crate::crc32c::checksum;
use crate::kernel::{PinTableKernel, ReuseBarrier};
use crate::little_endian::LeReader;
use crate::media::sync_full;
use crate::pages::collection::{reachable, retirement_plan};
use crate::pages::table::PageTable;
use crate::pages::{index_name, MAX_PAGE_BYTES, PAGE_HEADER_BYTES, PAGE_SLOT_BYTES, SLOTS_NAME};
use crate::{
    Error, Media, PageRef, PinnedFrame, RootPin, SharedCachePool, StorageRequest, StorageUsage,
};

/// Paged storage for persistent tree nodes.
///
/// A node is written once as an immutable page together with the pages it
/// links to; `worth-relational` adapts this store to `worth_ptree::NodeStore`
/// so cold tree roots (old undo states) live on the media and page back in
/// through the shared frame cache on demand. New pages stay dirty and
/// resident until a writeback or checkpoint puts them in their slot; clean
/// pages are evicted under the [`crate::StorageBudgetEnvelope`] and re-read,
/// checksum-verified, when next needed.
#[derive(Clone)]
pub struct PagedNodeStore {
    inner: Arc<PagesInner>,
}

pub(crate) struct PagesInner {
    media: Arc<dyn Media>,
    home: HomeId,
    pool: SharedCachePool,
    state: Mutex<PagesState>,
}

pub(crate) struct PagesState {
    table: PageTable,
    pub(crate) pins: PinTableKernel,
    pub(crate) pinned_roots: BTreeMap<u64, PageRef>,
    next_pin: u64,
    dirty_bytes: u64,
    /// Slots a checkpoint's index already writes as free, still live here
    /// until that checkpoint's manifest is published (or abandoned). No new
    /// link or root pin may name them meanwhile.
    retiring: BTreeSet<u64>,
}

/// What the page half of a checkpoint produced.
pub(crate) struct PagesCheckpoint {
    pub(crate) retired: usize,
}

fn encode_slot(generation: u64, payload: &[u8]) -> Result<Vec<u8>, Error> {
    let len = page_len(payload)?;
    let mut slot = Vec::with_capacity(PAGE_HEADER_BYTES + payload.len());
    slot.extend_from_slice(&generation.to_le_bytes());
    slot.extend_from_slice(&len.to_le_bytes());
    let crc = checksum(&[&slot, payload]);
    slot.extend_from_slice(&crc.to_le_bytes());
    slot.extend_from_slice(payload);
    Ok(slot)
}

/// The length field of a page payload, refusing one larger than a slot holds.
fn page_len(payload: &[u8]) -> Result<u32, Error> {
    let too_large = || Error::TooLarge {
        bytes: usize_to_u64(payload.len()),
        limit: usize_to_u64(MAX_PAGE_BYTES),
    };
    if payload.len() > MAX_PAGE_BYTES {
        return Err(too_large());
    }
    u32::try_from(payload.len()).map_err(|_| too_large())
}

/// The byte offset of a page slot in the slots file.
fn slot_offset(slot: u64) -> u64 {
    slot * usize_to_u64(PAGE_SLOT_BYTES)
}

impl PagedNodeStore {
    pub(crate) fn open(
        media: Arc<dyn Media>,
        home: HomeId,
        pool: SharedCachePool,
        table: PageTable,
    ) -> Self {
        pool.forget(home);
        let state = PagesState {
            table,
            pins: PinTableKernel::new(),
            pinned_roots: BTreeMap::new(),
            next_pin: 0,
            dirty_bytes: 0,
            retiring: BTreeSet::new(),
        };
        Self {
            inner: Arc::new(PagesInner {
                media,
                home,
                pool,
                state: Mutex::new(state),
            }),
        }
    }

    /// Writes an immutable page that links to `children`, each of which
    /// must be live.
    pub fn write(&self, bytes: &[u8], children: &[PageRef]) -> Result<PageRef, Error> {
        self.inner.write(bytes, children)
    }

    /// The page's bytes, from the cache or, checksum-verified, from the media.
    pub fn read(&self, page: PageRef) -> Result<Arc<[u8]>, Error> {
        self.inner.read(page)
    }

    /// The pages `page` links to.
    pub fn children(&self, page: PageRef) -> Result<Vec<PageRef>, Error> {
        Ok(self.inner.state().table.live(page)?.children.clone())
    }

    /// Keeps `root` and every page reachable from it alive across
    /// checkpoints until the pin is dropped.
    pub fn pin_root(&self, root: PageRef) -> Result<RootPin, Error> {
        let mut state = self.inner.state();
        state.linkable(root)?;
        state.next_pin += 1;
        let pin_id = state.next_pin;
        state
            .pins
            .acquire_pin(pin_id, root.slot(), None)
            .map_err(|_| Error::PinRefused {
                reason: "the pin table refused a new pin",
            })?;
        state.pinned_roots.insert(pin_id, root);
        Ok(RootPin::new(self.inner.clone(), pin_id, root))
    }

    /// Keeps `page` resident in the cache until the guard is dropped.
    pub fn pin_frame(&self, page: PageRef) -> Result<PinnedFrame, Error> {
        let bytes = self.inner.read(page)?;
        let key = self.inner.key(page.slot());
        if !self
            .inner
            .pool
            .pin(key, page.generation(), usize_to_u64(bytes.len()))?
        {
            return Err(Error::PinRefused {
                reason: "the frame left the cache before it could be pinned",
            });
        }
        Ok(PinnedFrame::new(self.inner.pool.clone(), key, page))
    }

    /// The pool this store's frames live in.
    pub fn cache_pool(&self) -> &SharedCachePool {
        &self.inner.pool
    }

    pub(crate) fn checkpoint(
        &self,
        roots: &[PageRef],
        index_generation: u64,
    ) -> Result<PagesCheckpoint, Error> {
        self.inner.checkpoint(roots, index_generation)
    }

    /// The checkpoint's manifest is published: retire the planned slots, let
    /// the verified guard admit them for reuse, and delete the old index.
    pub(crate) fn published(&self, previous_index: u64) -> Result<(), Error> {
        {
            let mut state = self.inner.state();
            for slot in std::mem::take(&mut state.retiring) {
                if let Some(live) = state.table.live_mut(slot)
                    && !live.on_media
                {
                    state.dirty_bytes -= u64::from(live.len);
                }
                self.inner.pool.remove(self.inner.key(slot));
                state.table.retire(slot);
            }
            state
                .table
                .admit_retired(ReuseBarrier::CompletedRetirement, &[]);
        }
        if previous_index != 0 {
            self.inner.media.remove(&index_name(previous_index))?;
        }
        Ok(())
    }

    /// The checkpoint's manifest was not published: every planned slot stays live.
    pub(crate) fn abandoned(&self) {
        self.inner.state().retiring.clear();
    }
}

impl PagesState {
    /// The live page `page` names, refused while it waits to be retired.
    fn linkable(&self, page: PageRef) -> Result<(), Error> {
        self.table.live(page)?;
        if self.retiring.contains(&page.slot()) {
            return Err(Error::PageMissing {
                slot: page.slot(),
                generation: page.generation(),
            });
        }
        Ok(())
    }
}

impl PagesInner {
    pub(crate) fn state(&self) -> MutexGuard<'_, PagesState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn key(&self, slot: u64) -> FrameKey {
        FrameKey {
            home: self.home,
            slot,
        }
    }

    fn write(&self, bytes: &[u8], children: &[PageRef]) -> Result<PageRef, Error> {
        let len = page_len(bytes)?;
        let mut state = self.state();
        for child in children {
            state.linkable(*child)?;
        }
        let envelope = self.pool.envelope();
        let size = u64::from(len);
        let usage = StorageUsage {
            dirty: state.dirty_bytes,
            ..StorageUsage::default()
        };
        if !envelope.admits(&usage, StorageRequest::Dirty(size)) {
            self.write_back(&mut state)?;
            let usage = StorageUsage {
                dirty: state.dirty_bytes,
                ..StorageUsage::default()
            };
            envelope.admit(&usage, StorageRequest::Dirty(size))?;
        }
        let crc = checksum(&[bytes]);
        let page = state.table.allocate(len, crc, children.to_vec());
        let frame: Arc<[u8]> = Arc::from(bytes);
        let mut inserted = self.pool.insert(
            self.key(page.slot()),
            page.generation(),
            frame.clone(),
            true,
        );
        if matches!(inserted, Err(Error::CacheSaturated { .. })) && state.dirty_bytes > 0 {
            if let Err(error) = self.write_back(&mut state) {
                state.table.release_unwritten(page);
                return Err(error);
            }
            inserted = self
                .pool
                .insert(self.key(page.slot()), page.generation(), frame, true);
        }
        if let Err(error) = inserted {
            state.table.release_unwritten(page);
            return Err(error);
        }
        state.dirty_bytes += size;
        Ok(page)
    }

    pub(crate) fn read(&self, page: PageRef) -> Result<Arc<[u8]>, Error> {
        let key = self.key(page.slot());
        let len = {
            let state = self.state();
            let live = state.table.live(page)?;
            if let Some(bytes) = self.pool.lookup(key, page.generation()) {
                return Ok(bytes);
            }
            if !live.on_media {
                return Err(Error::PageMissing {
                    slot: page.slot(),
                    generation: page.generation(),
                });
            }
            u32_to_usize(live.len)
        };
        let offset = slot_offset(page.slot());
        let raw = self
            .media
            .read_range(SLOTS_NAME, offset, PAGE_HEADER_BYTES + len)?;
        let payload = decode_slot(&raw, page, offset)?;
        let state = self.state();
        state.table.live(page)?;
        if let Some(bytes) = self.pool.lookup(key, page.generation()) {
            return Ok(bytes);
        }
        // Residency only spares a later read: a shard whose slice of the
        // cache dirty or pinned frames hold refuses the frame, not the read.
        match self
            .pool
            .insert(key, page.generation(), payload.clone(), false)
        {
            Ok(()) | Err(Error::CacheSaturated { .. }) => Ok(payload),
            Err(error) => Err(error),
        }
    }

    /// Writes every dirty frame of this home into its slot, except pages
    /// waiting to be retired, and syncs the slots once. Only a completed
    /// sync lets a frame count as on the media and leave the dirty set: a
    /// failed one leaves every frame dirty (and fuses the media).
    fn write_back(&self, state: &mut PagesState) -> Result<(), Error> {
        let mut written = Vec::new();
        for (slot, generation, bytes) in self.pool.dirty_frames(self.home) {
            let current = state.table.live_mut(slot).map(|live| live.generation);
            if state.retiring.contains(&slot) || current != Some(generation) {
                continue;
            }
            let encoded = encode_slot(generation, &bytes)?;
            self.media
                .write_at(SLOTS_NAME, slot_offset(slot), &encoded)?;
            written.push((slot, generation, usize_to_u64(bytes.len())));
        }
        if !written.is_empty() {
            sync_full(self.media.as_ref(), SLOTS_NAME)?;
        }
        for (slot, generation, len) in written {
            if let Some(live) = state.table.live_mut(slot) {
                live.on_media = true;
            }
            self.pool.mark_clean(self.key(slot), generation);
            state.dirty_bytes -= len;
        }
        Ok(())
    }

    /// The page half of a checkpoint: plan the retirement of unreachable
    /// pages, write back and sync every other dirty page, and durably write
    /// an index without the planned pages. Nothing is retired in memory
    /// until [`PagedNodeStore::published`].
    fn checkpoint(
        &self,
        roots: &[PageRef],
        index_generation: u64,
    ) -> Result<PagesCheckpoint, Error> {
        let mut state = self.state();
        let mut protected: Vec<PageRef> = roots.to_vec();
        for root in state.pinned_roots.values() {
            if state.pins.is_root_protected(root.slot()) {
                protected.push(*root);
            }
        }
        let reach = reachable(&state.table, &protected)?;
        state.retiring = retirement_plan(&state.table, &reach).into_iter().collect();
        let written = self.write_index(&mut state, index_generation);
        if written.is_err() {
            state.retiring.clear();
        }
        written.map(|()| PagesCheckpoint {
            retired: state.retiring.len(),
        })
    }

    fn write_index(&self, state: &mut PagesState, index_generation: u64) -> Result<(), Error> {
        self.write_back(state)?;
        let index = state.table.encode_index(&state.retiring)?;
        self.media
            .atomic_replace(&index_name(index_generation), &index)
    }
}

/// The payload of a slot read from the media, refusing a slot that holds
/// another generation or fails its checksum.
fn decode_slot(raw: &[u8], page: PageRef, offset: u64) -> Result<Arc<[u8]>, Error> {
    let mut reader = LeReader::new(SLOTS_NAME, raw);
    let generation = reader.u64()?;
    let len = reader.u32()?;
    let crc = reader.u32()?;
    if generation != page.generation() {
        return Err(Error::StaleGeneration {
            slot: page.slot(),
            presented: page.generation(),
            current: generation,
        });
    }
    let payload = reader.take(u32_to_usize(len))?;
    reader.end()?;
    if checksum(&[&generation.to_le_bytes(), &len.to_le_bytes(), payload]) != crc {
        return Err(Error::corrupt(SLOTS_NAME, offset, "page checksum mismatch"));
    }
    Ok(Arc::from(payload))
}
