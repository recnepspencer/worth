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

use std::collections::BTreeSet;

use crate::blob::index::{BlobIndex, ObjectEntry};
use crate::blob::segment::{chunk_bytes, index_name, object_record, segment_name};
use crate::blob::store::SyncPermit;
use crate::blob::BlobStore;
use crate::Error;

impl BlobStore {
    /// Compacts the deadest sealed segment past the threshold, if any;
    /// leaves a segment with a frame that no longer verifies to the
    /// scrubber and the readers.
    pub(crate) fn compact_one(
        &self,
        index: &mut BlobIndex,
        permit: &SyncPermit<'_>,
    ) -> Result<bool, Error> {
        let media = self.inner.media.as_ref();
        let percent = u64::from(self.inner.settings.compact_dead_percent);
        let victim = index
            .sealed()
            .filter(|(_, segment)| segment.live > 0 && segment.dead() * 100 > segment.len * percent)
            .max_by_key(|(_, segment)| segment.dead())
            .map(|(id, _)| id);
        let Some(victim) = victim else {
            return Ok(false);
        };
        let chunks: Vec<_> = index
            .chunks
            .iter()
            .filter(|(_, at)| at.segment == victim)
            .map(|(id, at)| (*id, *at))
            .collect();
        let objects: Vec<_> = index
            .objects
            .iter()
            .filter(|(_, entry)| entry.at.segment == victim)
            .map(|(blob, entry)| (*blob, *entry))
            .collect();
        let mut frames = Vec::with_capacity(chunks.len() + objects.len());
        for (id, at) in &chunks {
            let frame = self.frame(*at)?;
            if chunk_bytes(&frame, id).is_none() {
                return Ok(false);
            }
            frames.push(frame);
        }
        for (blob, entry) in &objects {
            let frame = self.frame(entry.at)?;
            if object_record(&frame, *blob).is_none() {
                return Ok(false);
            }
            frames.push(frame);
        }
        let placed = index.append(media, &frames)?;
        let touched: BTreeSet<u64> = placed.iter().map(|at| at.segment).collect();
        for segment in touched {
            index.sync(media, segment, permit)?;
        }
        let (chunk_places, object_places) = placed.split_at(chunks.len());
        for ((id, _), at) in chunks.iter().zip(chunk_places) {
            index.insert_chunk(*id, *at);
        }
        for ((blob, entry), at) in objects.iter().zip(object_places) {
            let moved = ObjectEntry {
                at: *at,
                lease: entry.lease,
            };
            index.insert_object(*blob, moved);
        }
        Ok(true)
    }

    /// Unlinks a sealed segment nothing live remains in, then its index.
    pub(crate) fn unlink_segment(&self, index: &mut BlobIndex, segment: u64) -> Result<(), Error> {
        let media = self.inner.media.as_ref();
        media.remove(&segment_name(segment))?;
        index.segments.remove(&segment);
        media.remove(&index_name(segment))
    }
}
