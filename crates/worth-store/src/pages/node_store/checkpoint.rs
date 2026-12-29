//! Lock-free checkpoint and reclamation phases of `PagedNodeStore`:
//! snapshot the dirty overlay under the page mutex (microseconds), then run all
//! CoW block encoding, media writes, and fsyncs completely outside the mutex.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::{slot_offset, PagesCheckpoint, PagesInner, PagesState};
use crate::kernel::ReuseBarrier;
use crate::media::sync_full;
use crate::pages::checkpoint_view::CheckpointSnapshot;
use crate::pages::collection::{reachable, retirement_plan};
use crate::pages::cow_encode::{encode_incremental, IncrementalInput};
use crate::pages::cow_reclaim::{encode_compacted, CompactInput};
use crate::pages::disk_index::DiskMeta;
use crate::pages::index_cache::{BlockCache, ChildrenCache, InternalCache};
use crate::pages::index_wire::IndexContext;
use crate::pages::table::Slot;
use crate::pages::write_back::write_frames_unlocked;
use crate::pages::{blocks_name, children_name, SLOTS_NAME};
use crate::{Error, Media, PageRef};

/// Keeps a CoW arena's `blocks`/`children` files alive across an off-lock cold
/// media read; the last reader dropping a superseded arena unlinks it.
pub(super) struct ArenaGuard<'a> {
    inner: &'a PagesInner,
    arena: u64,
}

impl<'a> ArenaGuard<'a> {
    pub(super) fn acquire(inner: &'a PagesInner, state: &mut PagesState, arena: u64) -> Self {
        if arena != 0 {
            *state.active_arenas.entry(arena).or_default() += 1;
        }
        Self { inner, arena }
    }
}

impl Drop for ArenaGuard<'_> {
    fn drop(&mut self) {
        if self.arena == 0 {
            return;
        }
        let to_remove = {
            let mut state = self.inner.state();
            let remaining = match state.active_arenas.get_mut(&self.arena) {
                Some(count) => {
                    *count -= 1;
                    let left = *count;
                    if left == 0 {
                        state.active_arenas.remove(&self.arena);
                    }
                    left
                }
                None => 0,
            };
            if remaining == 0 {
                state.deferred_unlinks.remove(&self.arena)
            } else {
                None
            }
        };
        if let Some(files) = to_remove {
            for name in files {
                drop(self.inner.media.remove(&name));
            }
        }
    }
}

struct DirtySnapshot {
    prev: Option<DiskMeta>,
    caches: (BlockCache, InternalCache, ChildrenCache),
    overlay: BTreeMap<u64, (u64, Slot)>,
    frames: Vec<(u64, u64, Arc<[u8]>)>,
    slot_count: u64,
    min_new_generation: u64,
    snapshot_seq: u64,
    unsynced: bool,
    free_hints: Vec<(u64, u64)>,
    pinned_roots: Vec<PageRef>,
}

impl PagesInner {
    fn snapshot_dirty(&self) -> DirtySnapshot {
        let state = self.state();
        let overlay = state.table.overlay().clone();
        let frames: Vec<(u64, u64, Arc<[u8]>)> = self
            .pool
            .dirty_frames(self.home)
            .into_iter()
            .filter(|&(slot, generation, _)| {
                matches!(
                    overlay.get(&slot),
                    Some((_, Slot::Live(live))) if live.generation == generation && !live.on_media
                )
            })
            .collect();
        let pinned_roots: Vec<PageRef> = state
            .pinned_roots
            .values()
            .copied()
            .filter(|root| state.pins.is_root_protected(root.slot()))
            .collect();
        DirtySnapshot {
            prev: state.table.disk_meta(),
            caches: state.table.disk_caches(self.pool.envelope()),
            overlay,
            frames,
            slot_count: state.table.slot_count(),
            min_new_generation: state.table.min_new_generation(),
            snapshot_seq: state.table.seq(),
            unsynced: state.unsynced_seq > 0,
            free_hints: state.table.free_hints(),
            pinned_roots,
        }
    }

    pub(super) fn checkpoint_incremental(
        &self,
        roots: &[PageRef],
        index_generation: u64,
    ) -> Result<PagesCheckpoint, Error> {
        // Phase 1: microsecond snapshot under page mutex, then release immediately.
        let snap = self.snapshot_dirty();
        // Phase 2: ALL writes, CoW encoding, and fsyncs run OUTSIDE the page mutex.
        let empty = BTreeSet::new();
        let flushed = write_frames_unlocked(self.media.as_ref(), &snap.frames, &empty)?;
        let need_sync = !flushed.is_empty() || snap.unsynced;
        if need_sync {
            sync_full(self.media.as_ref(), SLOTS_NAME)?;
        }
        let ctx = IndexContext::new(self.home, index_generation);
        let published = encode_incremental(
            self.media.as_ref(),
            IncrementalInput {
                prev: snap.prev,
                caches: snap.caches,
                overlay: &snap.overlay,
                slot_count: snap.slot_count,
                min_new_generation: snap.min_new_generation,
                snapshot_seq: snap.snapshot_seq,
                free_hints: &snap.free_hints,
                ctx,
                roots,
            },
        )?;
        Ok(PagesCheckpoint {
            retired: 0,
            published,
            flushed,
            slots_synced: need_sync,
        })
    }

    pub(super) fn checkpoint_reclaim(
        &self,
        roots: &[PageRef],
        index_generation: u64,
    ) -> Result<PagesCheckpoint, Error> {
        let snap = self.snapshot_dirty();
        let mut protected: Vec<PageRef> = roots.to_vec();
        protected.extend(snap.pinned_roots);
        let disk_snap = CheckpointSnapshot::load(snap.prev.as_ref(), self.media.as_ref())?;
        let reach = reachable(&disk_snap, &snap.overlay, snap.slot_count, &protected)?;
        let mut retiring: BTreeSet<u64> = retirement_plan(&disk_snap, &snap.overlay, &reach)
            .into_iter()
            .collect();
        // Briefly acquire mutex to fence concurrent pins/writes against `retiring`.
        {
            let mut state = self.state();
            let mut extra_roots: Vec<PageRef> = Vec::new();
            for root in state.pinned_roots.values() {
                if state.pins.is_root_protected(root.slot()) && retiring.contains(&root.slot()) {
                    extra_roots.push(*root);
                }
            }
            for (seq, slot_state) in state.table.overlay().values() {
                if *seq > snap.snapshot_seq
                    && let Slot::Live(live) = slot_state
                {
                    for child in &live.children {
                        if retiring.contains(&child.slot()) {
                            extra_roots.push(*child);
                        }
                    }
                }
            }
            if !extra_roots.is_empty() {
                let extra_reach = reachable(
                    &disk_snap,
                    state.table.overlay(),
                    snap.slot_count,
                    &extra_roots,
                )?;
                retiring.retain(|&slot| !extra_reach.contains(slot));
            }
            state.retiring = retiring.clone();
        }
        // All heavy I/O runs OUTSIDE the page mutex.
        let result = (|| -> Result<PagesCheckpoint, Error> {
            let flushed = write_frames_unlocked(self.media.as_ref(), &snap.frames, &retiring)?;
            let need_sync = !flushed.is_empty() || snap.unsynced;
            if need_sync {
                sync_full(self.media.as_ref(), SLOTS_NAME)?;
            }
            let ctx = IndexContext::new(self.home, index_generation);
            let published = encode_compacted(
                self.media.as_ref(),
                CompactInput {
                    snap: &disk_snap,
                    envelope: self.pool.envelope(),
                    overlay: &snap.overlay,
                    slot_count: snap.slot_count,
                    min_new_generation: snap.min_new_generation,
                    snapshot_seq: snap.snapshot_seq,
                    reach: &reach,
                    retiring: &retiring,
                    ctx,
                    roots,
                },
            )?;
            Ok(PagesCheckpoint {
                retired: retiring.len(),
                published,
                flushed,
                slots_synced: need_sync,
            })
        })();
        if result.is_err() {
            self.state().retiring.clear();
        }
        result
    }

    pub(super) fn published(
        &self,
        previous_index: u64,
        checkpoint: PagesCheckpoint,
    ) -> Result<(), Error> {
        let media = self.media.as_ref();
        let (mut released, mut cleaned, truncate_to);
        {
            let mut state = self.state();
            for (slot, generation) in checkpoint.flushed {
                if let Some(live) = state.table.overlay_live_mut(slot)
                    && live.generation == generation
                    && !live.on_media
                {
                    live.on_media = true;
                    state.dirty_bytes -= u64::from(live.len);
                }
                self.pool.mark_clean(self.key(slot), generation);
            }
            if checkpoint.slots_synced && state.unsynced_seq <= checkpoint.published.snapshot_seq {
                state.unsynced_seq = 0;
            }
            for slot in std::mem::take(&mut state.retiring) {
                if let Some(live) = state.table.overlay_live_mut(slot)
                    && !live.on_media
                {
                    state.dirty_bytes -= u64::from(live.len);
                }
                self.pool.remove(self.key(slot));
            }
            let new_arena = checkpoint.published.disk.arena();
            let dead_arenas;
            (released, dead_arenas, cleaned) =
                state.table.supersede(media, previous_index, new_arena);
            for arena in dead_arenas {
                let files = vec![blocks_name(arena), children_name(arena)];
                if state.active_arenas.get(&arena).copied().unwrap_or(0) > 0 {
                    state.deferred_unlinks.insert(arena, files);
                } else {
                    released.extend(files);
                }
            }
            truncate_to = state
                .table
                .commit_published(checkpoint.published, ReuseBarrier::CompletedRetirement, &[])
                .map(|new_slots| slot_offset(state.table.readable_end(new_slots)));
            if truncate_to.is_some() {
                state.truncating_tail = true;
            }
        }
        if let Some(target_len) = truncate_to {
            struct TruncateFence<'a>(&'a PagesInner);
            impl Drop for TruncateFence<'_> {
                fn drop(&mut self) {
                    let mut state = self.0.state();
                    state.truncating_tail = false;
                    self.0.truncate_done.notify_all();
                }
            }
            let _fence = TruncateFence(self);
            let truncated = match media.stat(SLOTS_NAME) {
                Ok(Some(len)) if len > target_len => {
                    let truncated = media.truncate(SLOTS_NAME, target_len);
                    if truncated.is_ok() {
                        let mut state = self.state();
                        state.unsynced_seq = state.unsynced_seq.max(state.table.seq().max(1));
                    }
                    truncated
                }
                Ok(_) => Ok(()),
                Err(error) => Err(error),
            };
            cleaned = cleaned.and(truncated);
        }
        for artifact in released {
            let removed = match media.remove(&artifact) {
                Ok(()) | Err(Error::NotFound { .. }) => Ok(()),
                Err(error) => Err(error),
            };
            cleaned = cleaned.and(removed);
        }
        cleaned
    }
}
