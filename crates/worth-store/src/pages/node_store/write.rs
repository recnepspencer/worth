//! Off-lock page write validation and slot allocation helpers for `PagesInner`.
//!
//! Ensures neither cold child-link validation (even across >16 leaf groups) nor
//! free-slot refill / verification / retained-index checks ever perform media
//! I/O while holding `PagesInner::state`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_id::usize_to_u64;

use super::checkpoint::ArenaGuard;
use super::PagesInner;
use crate::cache::{Evicted, NewFrame};
use crate::pages::index_wire::{DiskSlot, SLOTS_PER_LEAF};
use crate::pages::table::AllocateStep;
use crate::pages::write_back::page_len;
use crate::pages::MAX_PAGE_CHILDREN;
use crate::{Error, PageRef, StorageRequest, StorageUsage};

impl PagesInner {
    pub(super) fn write(&self, bytes: &[u8], children: &[PageRef]) -> Result<PageRef, Error> {
        let len = page_len(bytes)?;
        if children.len() > MAX_PAGE_CHILDREN {
            return Err(Error::TooLarge {
                bytes: usize_to_u64(children.len()).saturating_mul(16),
                limit: usize_to_u64(MAX_PAGE_CHILDREN).saturating_mul(16),
            });
        }
        let frame: Arc<[u8]> = Arc::from(bytes);
        self.allocate_validated_off_lock(len, frame, children)
    }

    /// Validates all `children`, allocates a slot, and inserts the dirty frame
    /// atomically under the page mutex without performing any media read while
    /// holding `self.state`.
    fn allocate_validated_off_lock(
        &self,
        len: u32,
        frame: Arc<[u8]>,
        children: &[PageRef],
    ) -> Result<PageRef, Error> {
        let mut local_ctx = None;
        let mut local_leaves: BTreeMap<u64, [DiskSlot; SLOTS_PER_LEAF]> = BTreeMap::new();
        let envelope = self.pool.envelope();
        let size = u64::from(len);
        loop {
            // Declared before the state guard: an evicted node's drop can take it.
            let mut evicted = Evicted::new();
            let off_lock = {
                let mut state = self.state();
                while state.truncating_tail {
                    state = self.wait_truncate(state);
                }
                if state.table.disk_ctx() != local_ctx {
                    local_leaves.clear();
                    local_ctx = state.table.disk_ctx();
                }
                let mut missing_groups = BTreeSet::new();
                for &child in children {
                    if state.retiring.contains(&child.slot()) {
                        return Err(Error::PageMissing {
                            slot: child.slot(),
                            generation: child.generation(),
                        });
                    }
                    match state.table.live_in_memory(child, &local_leaves) {
                        Some(Ok(_)) => {}
                        Some(Err(err)) => return Err(err),
                        None => {
                            missing_groups.insert(child.slot() / usize_to_u64(SLOTS_PER_LEAF));
                        }
                    }
                }
                if !missing_groups.is_empty() {
                    let Some((meta, internals)) = state.table.disk_load_plan() else {
                        return Err(Error::corrupt(
                            "pages/index",
                            0,
                            "missing index for child validation",
                        ));
                    };
                    let guard = ArenaGuard::acquire(self, &mut state, meta.arena);
                    OffLockWork::ChildLeaves {
                        meta,
                        internals,
                        groups: missing_groups,
                        _guard: guard,
                    }
                } else {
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
                    match state.table.try_allocate(len, children)? {
                        AllocateStep::Done(page) => {
                            let admit = |evicted: &mut Evicted| {
                                self.pool.insert(
                                    NewFrame {
                                        key: self.key(page.slot()),
                                        generation: page.generation(),
                                        bytes: frame.clone(),
                                        dirty: true,
                                    },
                                    evicted,
                                )
                            };
                            let mut inserted = admit(&mut evicted);
                            if matches!(inserted, Err(Error::CacheSaturated { .. }))
                                && state.dirty_bytes > 0
                            {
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
                            return Ok(page);
                        }
                        AllocateStep::RefillFree(meta) => {
                            let guard = ArenaGuard::acquire(self, &mut state, meta.arena);
                            OffLockWork::RefillFree {
                                meta,
                                _guard: guard,
                            }
                        }
                        AllocateStep::LoadMainLeaf {
                            meta,
                            internals,
                            group,
                        } => {
                            let guard = ArenaGuard::acquire(self, &mut state, meta.arena);
                            OffLockWork::MainLeaf {
                                meta,
                                internals,
                                group,
                                _guard: guard,
                            }
                        }
                        AllocateStep::LoadRetainedLeaf {
                            index,
                            meta,
                            internals,
                            group,
                        } => {
                            let guard = ArenaGuard::acquire(self, &mut state, meta.arena);
                            OffLockWork::RetainedLeaf {
                                index,
                                meta,
                                internals,
                                group,
                                _guard: guard,
                            }
                        }
                    }
                }
            };
            match off_lock {
                OffLockWork::ChildLeaves {
                    meta,
                    mut internals,
                    groups,
                    _guard,
                } => {
                    let mut loaded = Vec::with_capacity(groups.len());
                    for group in groups {
                        let leaf =
                            meta.load_leaf_cached(self.media.as_ref(), group, &mut internals)?;
                        loaded.push((group, leaf));
                    }
                    for (group, leaf) in &loaded {
                        local_leaves.insert(*group, *leaf);
                    }
                    local_ctx = Some(meta.ctx);
                    let mut state = self.state();
                    for (group, leaf) in loaded {
                        state
                            .table
                            .cache_loaded_leaf(meta.ctx, group, leaf, &internals);
                    }
                }
                OffLockWork::RefillFree { meta, _guard } => {
                    let mut scanned = Vec::new();
                    meta.for_each_slot(self.media.as_ref(), |slot, entry| {
                        if !entry.live {
                            scanned.push((slot, entry.generation));
                        }
                        Ok(())
                    })?;
                    let mut state = self.state();
                    state.table.apply_free_refill(meta.ctx, scanned);
                }
                OffLockWork::MainLeaf {
                    meta,
                    mut internals,
                    group,
                    _guard,
                } => {
                    let leaf = meta.load_leaf_cached(self.media.as_ref(), group, &mut internals)?;
                    let mut state = self.state();
                    state
                        .table
                        .cache_loaded_leaf(meta.ctx, group, leaf, &internals);
                }
                OffLockWork::RetainedLeaf {
                    index,
                    meta,
                    mut internals,
                    group,
                    _guard,
                } => {
                    let leaf = meta.load_leaf_cached(self.media.as_ref(), group, &mut internals)?;
                    let mut state = self.state();
                    state
                        .table
                        .cache_retained_leaf(index, meta.ctx, group, leaf, &internals);
                }
            }
        }
    }
}

enum OffLockWork<'a> {
    ChildLeaves {
        meta: crate::pages::disk_index::DiskMeta,
        internals: crate::pages::index_cache::InternalCache,
        groups: BTreeSet<u64>,
        _guard: ArenaGuard<'a>,
    },
    RefillFree {
        meta: crate::pages::disk_index::DiskMeta,
        _guard: ArenaGuard<'a>,
    },
    MainLeaf {
        meta: crate::pages::disk_index::DiskMeta,
        internals: crate::pages::index_cache::InternalCache,
        group: u64,
        _guard: ArenaGuard<'a>,
    },
    RetainedLeaf {
        index: usize,
        meta: crate::pages::disk_index::DiskMeta,
        internals: crate::pages::index_cache::InternalCache,
        group: u64,
        _guard: ArenaGuard<'a>,
    },
}
