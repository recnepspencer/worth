//! The chunk and object index: where every stored chunk and object record
//! lies, and what each segment holds.
//!
//! The index lives in memory and is the only authority readers, writers
//! and collection consult; every frame appended is indexed in the same
//! hold of the blob state lock, so a persisted index (see `index_file`)
//! always covers whole frames. Each segment tracks its length, how much of
//! it is synced, and its live bytes (the frames the index still names): a
//! sealed segment with none is unlinked, and one mostly dead is compacted.

use std::collections::BTreeMap;

use worth_id::usize_to_u64;

use crate::blob::segment::{header_frame, segment_name, Location, HEADER_BYTES};
use crate::blob::store::SyncPermit;
use crate::blob::{BlobId, ChunkId, LeaseId};
use crate::media::sync_full;
use crate::{Error, Media};

/// One stored object record, and the lease whose commit wrote it.
#[derive(Clone, Copy)]
pub(crate) struct ObjectEntry {
    pub(crate) at: Location,
    pub(crate) lease: LeaseId,
}

/// One segment's bookkeeping.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SegmentState {
    /// Bytes appended so far.
    pub(crate) len: u64,
    /// Bytes a completed full sync covers.
    pub(crate) durable: u64,
    /// Bytes of the frames the index names.
    pub(crate) live: u64,
    /// Its entries changed since its index file was written.
    pub(crate) dirty: bool,
}

impl SegmentState {
    pub(crate) fn dead(&self) -> u64 {
        self.len.saturating_sub(HEADER_BYTES + self.live)
    }
}

pub(crate) struct BlobIndex {
    pub(crate) chunks: BTreeMap<ChunkId, Location>,
    pub(crate) objects: BTreeMap<BlobId, ObjectEntry>,
    pub(crate) segments: BTreeMap<u64, SegmentState>,
    /// The segment appends go to; `None` until the first append.
    pub(crate) active: Option<u64>,
    /// An append to the active segment failed: its length past what the
    /// index knows is unknown, so the next append rolls.
    broken: bool,
    /// A segment sync failed. The device may have dropped the unsynced
    /// pages while marking them clean, so a retried sync could report
    /// lost frames durable: every later write and read refuses until the
    /// store reopens and recovers from what the media really holds (the
    /// inventory views still answer from the index). The
    /// refusal is `Poisoned`, or `Crashed` when the media crashed.
    poisoned: Option<Error>,
    pub(crate) next_segment: u64,
    roll_bytes: u64,
}

impl BlobIndex {
    pub(crate) fn new(roll_bytes: u64, next_segment: u64) -> Self {
        Self {
            chunks: BTreeMap::new(),
            objects: BTreeMap::new(),
            segments: BTreeMap::new(),
            active: None,
            broken: false,
            poisoned: None,
            next_segment: next_segment.max(1),
            roll_bytes,
        }
    }

    /// Moves `bytes` of live frames into (`gained`) or out of a segment.
    fn credit(&mut self, at: Location, gained: bool) {
        if let Some(segment) = self.segments.get_mut(&at.segment) {
            segment.live = if gained {
                segment.live + at.len
            } else {
                segment.live.saturating_sub(at.len)
            };
            segment.dirty = true;
        }
    }

    /// Names `at` as the chunk's frame; an older frame becomes dead.
    pub(crate) fn insert_chunk(&mut self, id: ChunkId, at: Location) {
        if let Some(old) = self.chunks.insert(id, at) {
            self.credit(old, false);
        }
        self.credit(at, true);
    }

    pub(crate) fn remove_chunk(&mut self, id: &ChunkId) -> Option<Location> {
        let at = self.chunks.remove(id)?;
        self.credit(at, false);
        Some(at)
    }

    pub(crate) fn insert_object(&mut self, blob: BlobId, entry: ObjectEntry) {
        if let Some(old) = self.objects.insert(blob, entry) {
            self.credit(old.at, false);
        }
        self.credit(entry.at, true);
    }

    pub(crate) fn remove_object(&mut self, blob: BlobId) -> Option<ObjectEntry> {
        let entry = self.objects.remove(&blob)?;
        self.credit(entry.at, false);
        Some(entry)
    }

    /// Recomputes every segment's live bytes from the entries.
    pub(crate) fn recount(&mut self) {
        for segment in self.segments.values_mut() {
            segment.live = 0;
        }
        let entries = self
            .chunks
            .values()
            .chain(self.objects.values().map(|o| &o.at));
        for at in entries {
            if let Some(segment) = self.segments.get_mut(&at.segment) {
                segment.live += at.len;
            }
        }
    }

    /// Appends `frames` to the active segment, rolling to a fresh one
    /// whenever the next frame would carry it past the roll size; frames
    /// bound for one segment go down in one append. Answers each frame's
    /// location; the caller indexes them before releasing the lock.
    pub(crate) fn append(
        &mut self,
        media: &dyn Media,
        frames: &[Vec<u8>],
    ) -> Result<Vec<Location>, Error> {
        self.healthy()?;
        let mut placed = Vec::with_capacity(frames.len());
        let mut run = Vec::new();
        for frame in frames {
            let len = usize_to_u64(frame.len());
            let room = self.active.filter(|_| !self.broken).and_then(|active| {
                let state = self.segments.get(&active)?;
                let at = state.len + usize_to_u64(run.len());
                (at + len <= self.roll_bytes || at == HEADER_BYTES).then_some((active, at))
            });
            let (segment, offset) = match room {
                Some(room) => room,
                None => {
                    self.write_run(media, &mut run)?;
                    (self.roll(media)?, HEADER_BYTES)
                }
            };
            placed.push(Location {
                segment,
                offset,
                len,
            });
            run.extend_from_slice(frame);
        }
        self.write_run(media, &mut run)?;
        Ok(placed)
    }

    fn write_run(&mut self, media: &dyn Media, run: &mut Vec<u8>) -> Result<(), Error> {
        let Some(active) = self.active.filter(|_| !run.is_empty()) else {
            return Ok(());
        };
        let Some(expected) = self.segments.get(&active).map(|state| state.len) else {
            return Ok(());
        };
        let name = segment_name(active);
        let landed = media.append(&name, run).and_then(|offset| {
            if offset == expected {
                Ok(())
            } else {
                Err(Error::corrupt(
                    &name,
                    offset,
                    "segment length differs from the index",
                ))
            }
        });
        if let Err(error) = landed {
            self.broken = true;
            return Err(error);
        }
        if let Some(state) = self.segments.get_mut(&active) {
            state.len += usize_to_u64(run.len());
        }
        run.clear();
        Ok(())
    }

    /// Starts a fresh segment and makes it the active one.
    fn roll(&mut self, media: &dyn Media) -> Result<u64, Error> {
        let segment = self.next_segment;
        media.atomic_replace(&segment_name(segment), &header_frame(segment)?)?;
        self.next_segment += 1;
        self.segments.insert(
            segment,
            SegmentState {
                len: HEADER_BYTES,
                durable: HEADER_BYTES,
                live: 0,
                dirty: false,
            },
        );
        self.active = Some(segment);
        self.broken = false;
        Ok(segment)
    }

    /// The segments a full sync must cover before every frame in `deps` is
    /// durable, each with the length those frames need durable.
    pub(crate) fn unsynced(&self, deps: impl IntoIterator<Item = Location>) -> Vec<(u64, u64)> {
        let mut plan: BTreeMap<u64, u64> = BTreeMap::new();
        for at in deps {
            if let Some(state) = self.segments.get(&at.segment)
                && state.durable < at.end()
            {
                let needed = plan.entry(at.segment).or_default();
                *needed = (*needed).max(at.end());
            }
        }
        plan.into_iter().collect()
    }

    /// Every segment sync goes through here and [`Self::settle`], under
    /// the sync gate. Answers the length to sync `segment` to, `None`
    /// once its first `needed` bytes are durable (or it is gone): the
    /// segment's whole current length, so one sync covers every writer
    /// that appended before it.
    pub(crate) fn to_sync(
        &self,
        segment: u64,
        needed: u64,
        _permit: &SyncPermit<'_>,
    ) -> Result<Option<u64>, Error> {
        self.healthy()?;
        Ok(self
            .segments
            .get(&segment)
            .filter(|state| state.durable < needed)
            .map(|state| state.len))
    }

    /// Records how a full sync of `segment` to `len` went. A failure of a
    /// segment still present poisons; once poisoned, even a sync that
    /// reported success counts for nothing.
    pub(crate) fn settle(
        &mut self,
        segment: u64,
        len: u64,
        synced: Result<(), Error>,
        _permit: &SyncPermit<'_>,
    ) -> Result<(), Error> {
        match synced {
            Ok(()) => {
                self.healthy()?;
                if let Some(state) = self.segments.get_mut(&segment) {
                    state.durable = state.durable.max(len);
                }
                Ok(())
            }
            // A compaction copied its live frames durably and unlinked it.
            Err(_) if !self.segments.contains_key(&segment) => self.healthy(),
            Err(error) => {
                self.poison(&error);
                Err(error)
            }
        }
    }

    /// Syncs `segment` whole now, holding the state lock throughout.
    pub(crate) fn sync(
        &mut self,
        media: &dyn Media,
        segment: u64,
        permit: &SyncPermit<'_>,
    ) -> Result<(), Error> {
        let needed = self.segments.get(&segment).map_or(0, |state| state.len);
        let Some(len) = self.to_sync(segment, needed, permit)? else {
            return Ok(());
        };
        let synced = sync_full(media, &segment_name(segment));
        self.settle(segment, len, synced, permit)
    }

    /// Records that a sync of a segment still present failed.
    fn poison(&mut self, cause: &Error) {
        let refusal = if matches!(cause, Error::Crashed) {
            Error::Crashed
        } else {
            Error::Poisoned
        };
        self.poisoned.get_or_insert(refusal);
    }

    /// Refuses once a failed segment sync poisoned the index.
    pub(crate) fn healthy(&self) -> Result<(), Error> {
        self.poisoned.clone().map_or(Ok(()), Err)
    }

    /// The sealed segments: every one but the active one.
    pub(crate) fn sealed(&self) -> impl Iterator<Item = (u64, SegmentState)> + '_ {
        self.segments
            .iter()
            .filter(|(id, _)| Some(**id) != self.active)
            .map(|(id, state)| (*id, *state))
    }

    /// Adopts a recovered segment (`active` for the newest).
    pub(crate) fn adopt(&mut self, segment: u64, len: u64, dirty: bool, active: bool) {
        self.segments.insert(
            segment,
            SegmentState {
                len,
                durable: len,
                live: 0,
                dirty,
            },
        );
        if active {
            self.active = Some(segment);
        }
    }
}
