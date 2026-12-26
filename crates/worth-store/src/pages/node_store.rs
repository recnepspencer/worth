//! `PagedNodeStore`: tree nodes as checksummed pages behind the frame cache.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};

use worth_id::{u32_to_usize, usize_to_u64, HomeId};

use crate::cache::{Evicted, FrameKey, NewFrame};
use crate::kernel::{PinTableKernel, ReuseBarrier};
use crate::media::{sync_full, FusedMedia};
use crate::pages::checkpoint_view::CheckpointSnapshot;
use crate::pages::collection::{reachable, retirement_plan, SlotBits};
use crate::pages::table::{PageTable, PublishedIndex};
use crate::pages::write_back::{decode_slot, page_len};
use crate::pages::{index_name, MAX_PAGE_CHILDREN, PAGE_HEADER_BYTES, PAGE_SLOT_BYTES, SLOTS_NAME};
use crate::{
    DecodedCache, Error, Media, PageRef, PinnedFrame, RootPin, SharedCachePool, StorageRequest,
    StorageUsage,
};

/// Paged storage for persistent tree nodes.
#[derive(Clone)]
pub struct PagedNodeStore {
    inner: Arc<PagesInner>,
}

pub(crate) struct PagesInner {
    pub(super) media: Arc<FusedMedia>,
    pub(super) home: HomeId,
    pub(super) pool: SharedCachePool,
    state: Mutex<PagesState>,
}

pub(crate) struct PagesState {
    pub(super) table: PageTable,
    pub(crate) pins: PinTableKernel,
    pub(crate) pinned_roots: BTreeMap<u64, PageRef>,
    next_pin: u64,
    pub(super) dirty_bytes: u64,
    /// Slots a checkpoint's index already writes as free, still live here
    /// until that checkpoint's manifest is published (or abandoned). No new
    /// link or root pin may name them meanwhile.
    pub(super) retiring: BTreeSet<u64>,
    /// Prepared index waiting for manifest publication.
    pending_publish: Option<PublishedIndex>,
    /// Slots written since the slots file last synced: the next index
    /// syncs them before it names them.
    pub(super) unsynced: bool,
}

/// What the page half of a checkpoint produced.
pub(crate) struct PagesCheckpoint {
    pub(crate) retired: usize,
}

/// The byte offset of a page slot in the slots file.
pub(super) fn slot_offset(slot: u64) -> u64 {
    slot * usize_to_u64(PAGE_SLOT_BYTES)
}

impl PagedNodeStore {
    pub(crate) fn open(
        media: Arc<FusedMedia>,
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
            pending_publish: None,
            unsynced: false,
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
        self.inner.media.require_writer()?;
        self.inner.write(bytes, children)
    }

    /// The page's bytes, from the cache or, checksum-verified, from the media.
    pub fn read(&self, page: PageRef) -> Result<Arc<[u8]>, Error> {
        self.inner.read(page)
    }

    /// The pages `page` links to.
    pub fn children(&self, page: PageRef) -> Result<Vec<PageRef>, Error> {
        self.inner
            .state()
            .table
            .children(self.inner.media.as_ref(), page)
    }

    /// Keeps `root` and every page reachable from it alive across
    /// checkpoints until the pin is dropped.
    pub fn pin_root(&self, root: PageRef) -> Result<RootPin, Error> {
        let mut state = self.inner.state();
        state.linkable(self.inner.media.as_ref(), root)?;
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

    /// A new cache for values decoded from this store's pages.
    pub fn decoded_cache<T: Send + Sync + 'static>(&self) -> DecodedCache<T> {
        DecodedCache::new(self.inner.pool.clone(), self.inner.home)
    }

    pub(crate) fn checkpoint(
        &self,
        roots: &[PageRef],
        index_generation: u64,
    ) -> Result<PagesCheckpoint, Error> {
        self.inner.checkpoint(roots, index_generation)
    }

    /// The checkpoint's manifest is published: retire the planned slots, let
    /// the verified guard admit them for reuse, truncate any trimmed tail of
    /// `pages/slots.dat`, and delete the old index. Whatever a snapshot
    /// reader still shares stays (see `table::retained`).
    pub(crate) fn published(&self, previous_index: u64) -> Result<(), Error> {
        let media = self.inner.media.as_ref();
        let (released, mut cleaned);
        {
            let mut state = self.inner.state();
            for slot in std::mem::take(&mut state.retiring) {
                if let Some(live) = state.table.overlay_live_mut(slot)
                    && !live.on_media
                {
                    state.dirty_bytes -= u64::from(live.len);
                }
                self.inner.pool.remove(self.inner.key(slot));
            }
            (released, cleaned) = state.table.supersede(media, previous_index);
            if let Some(published) = state.pending_publish.take()
                && let Some(new_slots) =
                    state
                        .table
                        .commit_published(published, ReuseBarrier::CompletedRetirement, &[])
            {
                let target_len = slot_offset(state.table.readable_end(new_slots));
                let truncated = match media.stat(SLOTS_NAME) {
                    Ok(Some(len)) if len > target_len => {
                        let truncated = media.truncate(SLOTS_NAME, target_len);
                        if truncated.is_ok() {
                            state.unsynced = true;
                        }
                        truncated
                    }
                    Ok(_) => Ok(()),
                    Err(error) => Err(error),
                };
                cleaned = cleaned.and(truncated);
            }
        }
        for index in released {
            cleaned = cleaned.and(media.remove(&index));
        }
        cleaned
    }

    /// Keeps the replaced indexes an open found snapshot readers sharing,
    /// and every slot they read.
    pub(crate) fn retain(&self, shared: Vec<String>) -> Result<(), Error> {
        let media = self.inner.media.as_ref();
        self.inner
            .state()
            .table
            .retain(media, self.inner.home, shared)
    }

    /// The checkpoint's manifest was not published: every planned slot stays live.
    pub(crate) fn abandoned(&self) {
        let mut state = self.inner.state();
        state.retiring.clear();
        state.pending_publish = None;
    }
}

impl PagesState {
    fn linkable(&mut self, media: &dyn Media, page: PageRef) -> Result<(), Error> {
        self.table.live(media, page)?;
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

    pub(super) fn key(&self, slot: u64) -> FrameKey {
        FrameKey {
            home: self.home,
            slot,
        }
    }

    fn write(&self, bytes: &[u8], children: &[PageRef]) -> Result<PageRef, Error> {
        let len = page_len(bytes)?;
        if children.len() > MAX_PAGE_CHILDREN {
            return Err(Error::TooLarge {
                bytes: usize_to_u64(children.len()).saturating_mul(16),
                limit: usize_to_u64(MAX_PAGE_CHILDREN).saturating_mul(16),
            });
        }
        // Declared before the state guard: an evicted node's drop can take it.
        let mut evicted = Evicted::new();
        let mut state = self.state();
        for child in children {
            state.linkable(self.media.as_ref(), *child)?;
        }
        let envelope = self.pool.envelope();
        let size = u64::from(len);
        let usage = |state: &PagesState| StorageUsage {
            dirty: state.dirty_bytes,
            ..StorageUsage::default()
        };
        if !envelope.admits(&usage(&state), StorageRequest::Dirty(size)) {
            self.write_back(&mut state)?;
            envelope.admit(&usage(&state), StorageRequest::Dirty(size))?;
        }
        let page = state
            .table
            .allocate(self.media.as_ref(), len, children.to_vec())?;
        let frame: Arc<[u8]> = Arc::from(bytes);
        let admit = |evicted: &mut Evicted| {
            let frame = NewFrame {
                key: self.key(page.slot()),
                generation: page.generation(),
                bytes: frame.clone(),
                dirty: true,
            };
            self.pool.insert(frame, evicted)
        };
        let mut inserted = admit(&mut evicted);
        if matches!(inserted, Err(Error::CacheSaturated { .. })) && state.dirty_bytes > 0 {
            if let Err(error) = self.write_back(&mut state) {
                state.table.release_unwritten(page);
                return Err(error);
            }
            inserted = admit(&mut evicted);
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
            let mut state = self.state();
            let live = state.table.live(self.media.as_ref(), page)?;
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
        let mut evicted = Evicted::new();
        let mut state = self.state();
        state.table.live(self.media.as_ref(), page)?;
        if let Some(bytes) = self.pool.lookup(key, page.generation()) {
            return Ok(bytes);
        }
        let frame = NewFrame {
            key,
            generation: page.generation(),
            bytes: payload.clone(),
            dirty: false,
        };
        match self.pool.insert(frame, &mut evicted) {
            Ok(()) | Err(Error::CacheSaturated { .. }) => Ok(payload),
            Err(error) => Err(error),
        }
    }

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
        let snap = state.table.open_checkpoint_snapshot(self.media.as_ref())?;
        let reach = reachable(
            &snap,
            state.table.overlay(),
            state.table.slot_count(),
            &protected,
        )?;
        state.retiring = retirement_plan(&snap, state.table.overlay(), &reach)
            .into_iter()
            .collect();
        let written = self.write_index(&mut state, &snap, &reach, roots, index_generation);
        if written.is_err() {
            state.retiring.clear();
            state.pending_publish = None;
        }
        written.map(|()| PagesCheckpoint {
            retired: state.retiring.len(),
        })
    }

    fn write_index(
        &self,
        state: &mut PagesState,
        snap: &CheckpointSnapshot,
        reach: &SlotBits,
        roots: &[PageRef],
        index_generation: u64,
    ) -> Result<(), Error> {
        self.write_back(state)?;
        if state.unsynced {
            sync_full(self.media.as_ref(), SLOTS_NAME)?;
            state.unsynced = false;
        }
        let name = index_name(index_generation);
        let ctx = crate::pages::index_wire::IndexContext::new(self.home, index_generation);
        let (index, published) =
            state
                .table
                .encode_index(snap, reach, name.clone(), ctx, roots, &state.retiring)?;
        self.media.atomic_replace(&name, &index)?;
        state.pending_publish = Some(published);
        Ok(())
    }
}
