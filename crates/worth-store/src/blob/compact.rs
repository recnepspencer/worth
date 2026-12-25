//! Reclaiming segment disk space after collection.
//!
//! Collection only drops index entries; the frames stay where they are,
//! dead. A sealed segment left with nothing live is unlinked. A sealed
//! segment whose dead bytes pass the configured share is compacted: every
//! live frame is verified and copied to the active segment, the copies are
//! synced and indexed, the index is persisted, and only then is the old
//! segment unlinked. A crash before the index persists leaves the old
//! segment authoritative (the copies are dead tail frames); a crash after
//! it leaves an old segment nothing live names, unlinked by the next pass.

use std::cmp::Reverse;
use std::collections::BTreeSet;

use crate::blob::index::{BlobIndex, ObjectEntry};
use crate::blob::index_file::bound_readers;
use crate::blob::segment::{index_name, segment_name, verified_chunk, verified_object};
use crate::blob::{BlobId, BlobStore, ChunkId, LeaseId};
use crate::pages::SnapshotReaders;
use crate::Error;

/// A compaction victim's live frames, chunks first, then objects.
#[derive(Default)]
struct Live {
    chunks: Vec<ChunkId>,
    objects: Vec<(BlobId, LeaseId)>,
    frames: Vec<Vec<u8>>,
}

impl BlobStore {
    /// Compacts the deadest sealed segment past the threshold whose live
    /// frames all verify, if any. A segment with a frame that no longer
    /// verifies is left to the scrubber and the readers, and the next
    /// deadest is tried, so one rotted frame never stalls compaction.
    pub(super) fn compact_one(&self, index: &mut BlobIndex) -> Result<bool, Error> {
        let percent = u64::from(self.inner.settings.compact_dead_percent);
        let mut victims: Vec<(u64, u64)> = index
            .sealed()
            .filter(|(_, segment)| segment.live > 0 && segment.dead() * 100 > segment.len * percent)
            .map(|(id, segment)| (id, segment.dead()))
            .collect();
        victims.sort_by_key(|(_, dead)| Reverse(*dead));
        for (victim, _) in victims {
            if let Some(live) = self.verified_frames(index, victim)? {
                self.copy_forward(index, live)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The segment's live frames, each read and verified; `None` when one
    /// fails to verify.
    fn verified_frames(&self, index: &BlobIndex, victim: u64) -> Result<Option<Live>, Error> {
        let mut live = Live::default();
        for (id, at) in index.chunks().filter(|(_, at)| at.segment == victim) {
            let frame = self.frame(at)?;
            if verified_chunk(&frame, &id).is_none() {
                return Ok(None);
            }
            live.chunks.push(id);
            live.frames.push(frame);
        }
        for (blob, entry) in index.objects().filter(|(_, e)| e.at.segment == victim) {
            let frame = self.frame(entry.at)?;
            if verified_object(&frame, blob).is_none() {
                return Ok(None);
            }
            live.objects.push((blob, entry.lease));
            live.frames.push(frame);
        }
        Ok(Some(live))
    }

    /// Appends the copies, syncs them, then indexes them.
    fn copy_forward(&self, index: &mut BlobIndex, live: Live) -> Result<(), Error> {
        let media = self.inner.media.as_ref();
        let placed = index.append(media, &live.frames)?;
        let touched: BTreeSet<u64> = placed.iter().map(|at| at.segment).collect();
        for segment in touched {
            index.sync(media, segment)?;
        }
        let (chunk_places, object_places) = placed.split_at(live.chunks.len());
        for (id, at) in live.chunks.iter().zip(chunk_places) {
            index.insert_chunk(*id, *at);
        }
        for ((blob, lease), at) in live.objects.iter().zip(object_places) {
            let moved = ObjectEntry {
                at: *at,
                lease: *lease,
            };
            index.insert_object(*blob, moved);
        }
        Ok(())
    }

    /// Unlinks every sealed segment nothing live remains in, answering how
    /// many. Their index files already name nothing. A snapshot looks frames
    /// up in the index it loaded, so a reader of the newest revision
    /// published before that, or of an earlier one, keeps the segment. New
    /// snapshots wait until the unlinks are done.
    pub(super) fn unlink_empty(&self, index: &mut BlobIndex) -> Result<u64, Error> {
        let empty: Vec<(u64, u64)> = index
            .sealed()
            .filter(|(_, segment)| segment.live == 0)
            .map(|(id, segment)| (id, segment.read_through))
            .collect();
        if empty.is_empty() {
            return Ok(0);
        }
        let media = self.inner.media.as_ref();
        let readers = SnapshotReaders::exclude(media)?;
        let mut removed = 0;
        for (segment, recorded) in empty {
            // Never raised once recorded: a later reader found nothing here.
            let read_through = recorded.min(readers.newest_index());
            if !readers.hold_through(read_through) {
                self.unlink_segment(index, segment)?;
                removed += 1;
            } else if read_through != recorded {
                bound_readers(index, media, segment, read_through)?;
            }
        }
        Ok(removed)
    }

    /// Unlinks a sealed segment nothing live remains in, then its index.
    fn unlink_segment(&self, index: &mut BlobIndex, segment: u64) -> Result<(), Error> {
        let media = self.inner.media.as_ref();
        media.remove(&segment_name(segment))?;
        index.unlink(segment);
        media.remove(&index_name(segment))
    }
}
