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
use std::ops::Bound;
use std::sync::Arc;

use worth_id::usize_to_u64;

use crate::blob::segment::{header_frame, segment_name, Location, HEADER_BYTES};
use crate::blob::{BlobId, ChunkId, LeaseId};
use crate::media::sync_full;
use crate::{Error, Media};

/// One stored object record, the lease whose commit wrote it, and the
/// chunks it names, so collection reads no record from the media.
#[derive(Clone)]
pub(crate) struct ObjectEntry {
    pub(crate) at: Location,
    pub(crate) lease: LeaseId,
    pub(crate) chunks: Arc<[ChunkId]>,
}

impl ObjectEntry {
    pub(crate) fn new(at: Location, lease: LeaseId, chunks: &[ChunkId]) -> Self {
        Self {
            at,
            lease,
            chunks: chunks.into(),
        }
    }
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
    /// The newest revision whose snapshots may read a frame here, or
    /// [`ANY_REVISION`]. Its index file keeps it, so a reopened writer
    /// never mistakes a newer reader for one of these.
    pub(crate) read_through: u64,
    /// An entry left this segment (superseded, removed, or compacted):
    /// rewriting its index file would drop that entry, so only full
    /// `persist` (after syncing every newer segment) may rewrite it.
    pub(crate) lost_entries: bool,
}

/// The bound of a segment that holds live frames, or whose emptiness was
/// not durable when a revision was last published.
pub(crate) const ANY_REVISION: u64 = u64::MAX;

impl SegmentState {
    pub(crate) fn dead(&self) -> u64 {
        self.len.saturating_sub(HEADER_BYTES + self.live)
    }
}

pub(crate) struct BlobIndex {
    chunks: BTreeMap<ChunkId, Location>,
    objects: BTreeMap<BlobId, ObjectEntry>,
    segments: BTreeMap<u64, SegmentState>,
    /// The segment appends go to; `None` until the first append.
    active: Option<u64>,
    /// An append to the active segment failed: its length past what the
    /// index knows is unknown, so the next append rolls.
    broken: bool,
    next_segment: u64,
    roll_bytes: u64,
    /// See [`crate::BlobStore::revision`].
    revision: u64,
}

impl BlobIndex {
    pub(crate) fn new(roll_bytes: u64, next_segment: u64) -> Self {
        Self {
            chunks: BTreeMap::new(),
            objects: BTreeMap::new(),
            segments: BTreeMap::new(),
            active: None,
            broken: false,
            next_segment: next_segment.max(1),
            roll_bytes,
            revision: 0,
        }
    }

    pub(crate) fn chunk(&self, id: &ChunkId) -> Option<Location> {
        self.chunks.get(id).copied()
    }

    pub(crate) fn object(&self, blob: &BlobId) -> Option<&ObjectEntry> {
        self.objects.get(blob)
    }

    pub(super) fn revision(&self) -> u64 {
        self.revision
    }

    /// Something collection could delete may exist that did not before.
    pub(super) fn touched(&mut self) {
        self.revision += 1;
    }

    pub(crate) fn chunks(&self) -> impl ExactSizeIterator<Item = (ChunkId, Location)> + '_ {
        self.chunks.iter().map(|(id, at)| (*id, *at))
    }

    /// The ids of the chunks in `range`, in order.
    pub(super) fn chunk_ids(
        &self,
        range: (Bound<ChunkId>, Bound<ChunkId>),
    ) -> impl Iterator<Item = ChunkId> + '_ {
        self.chunks.range(range).map(|(id, _)| *id)
    }

    pub(crate) fn objects(&self) -> impl ExactSizeIterator<Item = (BlobId, &ObjectEntry)> + '_ {
        self.objects.iter().map(|(blob, entry)| (*blob, entry))
    }

    pub(crate) fn segments(&self) -> impl ExactSizeIterator<Item = (u64, SegmentState)> + '_ {
        self.segments.iter().map(|(id, state)| (*id, *state))
    }

    pub(crate) fn segment(&self, segment: u64) -> Option<SegmentState> {
        self.segments.get(&segment).copied()
    }

    /// Records that `segment`'s index file now matches its entries.
    pub(super) fn persisted(&mut self, segment: u64) {
        if let Some(state) = self.segments.get_mut(&segment) {
            state.dirty = false;
            state.lost_entries = false;
        }
    }

    /// Records the newest revision whose snapshots may read `segment`.
    pub(super) fn bound(&mut self, segment: u64, read_through: u64) {
        if let Some(state) = self.segments.get_mut(&segment) {
            state.read_through = read_through;
        }
    }

    /// Forgets an unlinked segment.
    pub(super) fn unlink(&mut self, segment: u64) {
        self.segments.remove(&segment);
    }

    /// Indexes an object recovery resolved, after every segment is
    /// adopted: a segment whose index file named the entry it replaces is
    /// marked for rewriting (live bytes are recounted afterwards).
    pub(super) fn resolve_object(&mut self, blob: BlobId, entry: ObjectEntry) {
        let segment = entry.at.segment;
        if let Some(old) = self.objects.insert(blob, entry)
            && old.at.segment != segment
            && let Some(segment) = self.segments.get_mut(&old.at.segment)
        {
            segment.dirty = true;
            segment.lost_entries = true;
        }
    }

    /// Moves `bytes` of live frames into (`gained`) or out of a segment.
    fn credit(&mut self, at: Location, gained: bool) {
        if let Some(segment) = self.segments.get_mut(&at.segment) {
            segment.live = if gained {
                segment.read_through = ANY_REVISION;
                segment.live + at.len
            } else {
                segment.lost_entries = true;
                segment.live.saturating_sub(at.len)
            };
            segment.dirty = true;
        }
    }

    /// Names `at` as the chunk's frame; an older frame becomes dead.
    pub(crate) fn insert_chunk(&mut self, id: ChunkId, at: Location) {
        self.touched();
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
        self.touched();
        let at = entry.at;
        if let Some(old) = self.objects.insert(blob, entry) {
            self.credit(old.at, false);
        }
        self.credit(at, true);
    }

    pub(crate) fn remove_object(&mut self, blob: BlobId) -> Option<ObjectEntry> {
        let entry = self.objects.remove(&blob)?;
        self.credit(entry.at, false);
        Some(entry)
    }

    /// Recomputes every segment's live bytes from the entries.
    pub(super) fn recount(&mut self) {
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
                read_through: ANY_REVISION,
                lost_entries: false,
            },
        );
        self.active = Some(segment);
        self.broken = false;
        Ok(segment)
    }

    /// The segments a full sync must cover before every frame in `deps` is
    /// durable, each with the length those frames need durable.
    pub(super) fn unsynced(&self, deps: impl IntoIterator<Item = Location>) -> Vec<(u64, u64)> {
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

    /// Every segment sync goes through here and [`Self::settle`]. Answers
    /// the length to sync `segment` to, `None` once its first `needed`
    /// bytes are durable (or it is gone): the segment's whole current
    /// length, so one sync covers every writer that appended before it. A
    /// failed sync fuses the store's media (see `FusedMedia`), so no later
    /// sync of the segment can count lost frames durable.
    pub(super) fn to_sync(&self, segment: u64, needed: u64) -> Option<u64> {
        self.segments
            .get(&segment)
            .filter(|state| state.durable < needed)
            .map(|state| state.len)
    }

    /// Records how a full sync of `segment` to `len` went.
    pub(crate) fn settle(
        &mut self,
        segment: u64,
        len: u64,
        synced: Result<(), Error>,
    ) -> Result<(), Error> {
        match synced {
            Ok(()) => {
                if let Some(state) = self.segments.get_mut(&segment) {
                    state.durable = state.durable.max(len);
                }
                Ok(())
            }
            // A compaction copied its live frames durably and unlinked it.
            Err(Error::NotFound { .. }) if !self.segments.contains_key(&segment) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Syncs `segment` whole now, holding the state lock throughout.
    pub(crate) fn sync(&mut self, media: &dyn Media, segment: u64) -> Result<(), Error> {
        let needed = self.segments.get(&segment).map_or(0, |state| state.len);
        let Some(len) = self.to_sync(segment, needed) else {
            return Ok(());
        };
        let synced = sync_full(media, &segment_name(segment));
        self.settle(segment, len, synced)
    }

    /// The sealed segments: every one but the active one.
    pub(crate) fn sealed(&self) -> impl Iterator<Item = (u64, SegmentState)> + '_ {
        self.segments
            .iter()
            .filter(|(id, _)| Some(**id) != self.active)
            .map(|(id, state)| (*id, *state))
    }

    pub(crate) fn is_active(&self, segment: u64) -> bool {
        self.active == Some(segment)
    }

    /// Adopts a recovered segment (`active` for the newest).
    pub(super) fn adopt(&mut self, segment: u64, state: SegmentState, active: bool) {
        self.segments.insert(segment, state);
        if active {
            self.active = Some(segment);
        }
    }
}
