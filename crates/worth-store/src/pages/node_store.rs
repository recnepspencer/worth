//! `PagedNodeStore`: tree nodes as checksummed pages behind the frame cache,
//! with copy-on-write 4 KiB index blocks and lock-free checkpoint sync.

mod checkpoint;
mod write;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use worth_id::{u32_to_usize, usize_to_u64, HomeId};

use crate::cache::{Evicted, FrameKey, NewFrame};
use crate::kernel::PinTableKernel;
use crate::media::FusedMedia;
use crate::pages::index_wire::SLOTS_PER_LEAF;
use crate::pages::table::{LiveMeta, PageTable, PublishedIndex};
use crate::pages::write_back::decode_slot;
use crate::pages::{PAGE_HEADER_BYTES, PAGE_SLOT_BYTES, SLOTS_NAME};
use crate::{DecodedCache, Error, Media, PageRef, PinnedFrame, RootPin, SharedCachePool};
use checkpoint::ArenaGuard;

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
    pub(super) truncate_done: Condvar,
}

pub(crate) struct PagesState {
    pub(super) table: PageTable,
    pub(crate) pins: PinTableKernel,
    pub(crate) pinned_roots: BTreeMap<u64, PageRef>,
    next_pin: u64,
    pub(super) dirty_bytes: u64,
    /// Slots an explicit reclamation pass already writes as free, still live here
    /// until that checkpoint's manifest is published (or abandoned). No new
    /// link or root pin may name them meanwhile.
    pub(super) retiring: BTreeSet<u64>,
    /// Highest overlay sequence written to `slots.dat` that has not yet been fsynced.
    pub(super) unsynced_seq: u64,
    /// True while a published reclamation pass is truncating `slots.dat` outside
    /// the mutex; writers wait on `truncate_done` so writeback never races tail
    /// truncation.
    pub(super) truncating_tail: bool,
    /// In-flight off-lock cold index/children reads pinned per CoW arena ID.
    pub(super) active_arenas: BTreeMap<u64, usize>,
    /// Dead arena files whose unlink was deferred while cold readers held that arena.
    pub(super) deferred_unlinks: BTreeMap<u64, Vec<String>>,
}

/// What the page half of a checkpoint produced (carried outside the page mutex
/// until manifest publication succeeds or is abandoned).
pub(crate) struct PagesCheckpoint {
    pub(crate) retired: usize,
    published: PublishedIndex,
    flushed: Vec<(u64, u64)>,
    slots_synced: bool,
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
            unsynced_seq: 0,
            truncating_tail: false,
            active_arenas: BTreeMap::new(),
            deferred_unlinks: BTreeMap::new(),
        };
        Self {
            inner: Arc::new(PagesInner {
                media,
                home,
                pool,
                state: Mutex::new(state),
                truncate_done: Condvar::new(),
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
        self.inner.children(page)
    }

    /// Keeps `root` and every page reachable from it alive across
    /// reclamation passes until the pin is dropped.
    pub fn pin_root(&self, root: PageRef) -> Result<RootPin, Error> {
        loop {
            self.inner.ensure_live(root)?;
            let mut state = self.inner.state();
            if state.retiring.contains(&root.slot()) {
                return Err(Error::PageMissing {
                    slot: root.slot(),
                    generation: root.generation(),
                });
            }
            match state.table.live_cached(root) {
                Some(Ok(_)) => {}
                Some(Err(err)) => return Err(err),
                None => continue,
            }
            state.next_pin += 1;
            let pin_id = state.next_pin;
            state
                .pins
                .acquire_pin(pin_id, root.slot())
                .map_err(|_| Error::PinRefused {
                    reason: "the pin table refused a new pin",
                })?;
            state.pinned_roots.insert(pin_id, root);
            return Ok(RootPin::new(self.inner.clone(), pin_id, root));
        }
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

    /// Ordinary incremental CoW checkpoint (`O(changed_blocks)`): snapshots the
    /// dirty overlay under the page mutex and runs all encoding, writes, and
    /// fsyncs completely outside the mutex.
    pub(crate) fn checkpoint(
        &self,
        roots: &[PageRef],
        index_generation: u64,
    ) -> Result<PagesCheckpoint, Error> {
        self.inner.checkpoint_incremental(roots, index_generation)
    }

    /// Explicit full reachability reclamation and CoW arena compaction pass,
    /// also running its heavy I/O and fsyncs outside the page mutex.
    pub(crate) fn reclaim(
        &self,
        roots: &[PageRef],
        index_generation: u64,
    ) -> Result<PagesCheckpoint, Error> {
        self.inner.checkpoint_reclaim(roots, index_generation)
    }

    /// The checkpoint's manifest is published: swap the published CoW index
    /// under a brief mutex hold, then truncate `slots.dat` and delete released
    /// index / dead arena files outside the mutex.
    pub(crate) fn published(
        &self,
        previous_index: u64,
        checkpoint: PagesCheckpoint,
    ) -> Result<(), Error> {
        self.inner.published(previous_index, checkpoint)
    }

    /// Keeps the replaced indexes an open found snapshot readers sharing,
    /// and every slot they read.
    pub(crate) fn retain(&self, shared: Vec<String>) -> Result<(), Error> {
        let media = self.inner.media.as_ref();
        self.inner
            .state()
            .table
            .retain(media, self.inner.home, shared, self.inner.pool.envelope())
    }

    /// The checkpoint's manifest was not published: every planned slot stays live.
    pub(crate) fn abandoned(&self) {
        self.inner.state().retiring.clear();
    }
}

impl PagesInner {
    pub(crate) fn state(&self) -> MutexGuard<'_, PagesState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn wait_truncate<'a>(
        &'a self,
        state: MutexGuard<'a, PagesState>,
    ) -> MutexGuard<'a, PagesState> {
        self.truncate_done
            .wait(state)
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn key(&self, slot: u64) -> FrameKey {
        FrameKey {
            home: self.home,
            slot,
        }
    }

    /// Verifies `page` is live, loading any cold CoW index block outside the
    /// page mutex so concurrent readers never stall on disk I/O.
    pub(crate) fn ensure_live(&self, page: PageRef) -> Result<LiveMeta, Error> {
        loop {
            let plan = {
                let mut state = self.state();
                if let Some(result) = state.table.live_cached(page) {
                    return result;
                }
                state.table.disk_load_plan().map(|(meta, internals)| {
                    let guard = ArenaGuard::acquire(self, &mut state, meta.arena);
                    (meta, internals, guard)
                })
            };
            let Some((meta, mut internals, _guard)) = plan else {
                return Err(Error::PageMissing {
                    slot: page.slot(),
                    generation: page.generation(),
                });
            };
            let group = page.slot() / usize_to_u64(SLOTS_PER_LEAF);
            let leaf = meta.load_leaf_cached(self.media.as_ref(), group, &mut internals)?;
            let mut state = self.state();
            state
                .table
                .cache_loaded_leaf(meta.ctx, group, leaf, &internals);
        }
    }

    pub(crate) fn children(&self, page: PageRef) -> Result<Vec<PageRef>, Error> {
        loop {
            let plan = {
                let mut state = self.state();
                match state.table.live_cached(page) {
                    Some(Ok(_)) => {
                        if let Some(children) = state.table.cached_children(page) {
                            return Ok(children);
                        }
                        state.table.disk_children_plan(page).map(|(meta, entry)| {
                            let guard = ArenaGuard::acquire(self, &mut state, meta.arena);
                            (meta, entry, guard)
                        })
                    }
                    Some(Err(err)) => return Err(err),
                    None => {
                        drop(state);
                        self.ensure_live(page)?;
                        continue;
                    }
                }
            };
            let Some((meta, entry, _guard)) = plan else {
                return Err(Error::PageMissing {
                    slot: page.slot(),
                    generation: page.generation(),
                });
            };
            let decoded = meta.load_children(self.media.as_ref(), page, entry)?;
            let mut state = self.state();
            state
                .table
                .cache_loaded_children(meta.ctx, page, decoded.clone());
            return Ok(decoded);
        }
    }

    pub(crate) fn read(&self, page: PageRef) -> Result<Arc<[u8]>, Error> {
        let key = self.key(page.slot());
        let len = loop {
            let plan = {
                let mut state = self.state();
                if let Some(result) = state.table.live_cached(page) {
                    let live = result?;
                    if let Some(bytes) = self.pool.lookup(key, page.generation()) {
                        return Ok(bytes);
                    }
                    if !live.on_media {
                        return Err(Error::PageMissing {
                            slot: page.slot(),
                            generation: page.generation(),
                        });
                    }
                    break u32_to_usize(live.len);
                }
                state.table.disk_load_plan().map(|(meta, internals)| {
                    let guard = ArenaGuard::acquire(self, &mut state, meta.arena);
                    (meta, internals, guard)
                })
            };
            let Some((meta, mut internals, _guard)) = plan else {
                return Err(Error::PageMissing {
                    slot: page.slot(),
                    generation: page.generation(),
                });
            };
            let group = page.slot() / usize_to_u64(SLOTS_PER_LEAF);
            let leaf = meta.load_leaf_cached(self.media.as_ref(), group, &mut internals)?;
            let mut state = self.state();
            state
                .table
                .cache_loaded_leaf(meta.ctx, group, leaf, &internals);
        };
        let offset = slot_offset(page.slot());
        let raw = self
            .media
            .read_range(SLOTS_NAME, offset, PAGE_HEADER_BYTES + len)?;
        let payload = decode_slot(&raw, page, offset)?;
        loop {
            // Declared before the state guard: an evicted node's drop can take it.
            let mut evicted = Evicted::new();
            let state = self.state();
            match state.table.live_cached(page) {
                Some(Ok(_)) => {
                    if let Some(bytes) = self.pool.lookup(key, page.generation()) {
                        return Ok(bytes);
                    }
                    let frame = NewFrame {
                        key,
                        generation: page.generation(),
                        bytes: payload.clone(),
                        dirty: false,
                    };
                    return match self.pool.insert(frame, &mut evicted) {
                        Ok(()) | Err(Error::CacheSaturated { .. }) => Ok(payload),
                        Err(error) => Err(error),
                    };
                }
                Some(Err(err)) => return Err(err),
                None => {
                    drop(state);
                    self.ensure_live(page)?;
                }
            }
        }
    }
}
