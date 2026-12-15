//! Incremental scrubbing: re-verify a bounded slice of chunks per step.

use std::ops::Bound;

use crate::blob::index::BlobIndex;
use crate::blob::read::Checked;
use crate::blob::segment::verified_chunk;
use crate::blob::{hex, BlobStore};
use crate::{BlobId, Error};

/// What one scrub step checked and found.
// v2-guard: plain-data
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ScrubReport {
    pub chunks_checked: u64,
    /// Chunks whose frames no longer verify (CRC32C and SHA-256); each was
    /// quarantined.
    pub corrupt_chunks: Vec<String>,
    /// Whether this step reached the last chunk; the next starts over.
    pub completed_pass: bool,
}

impl BlobStore {
    /// Re-verifies up to `max_chunks` chunks, in id order, after where the
    /// last step stopped: each chunk's frame must pass its CRC32C and its
    /// bytes must still hash to the chunk's id. A chunk that fails is
    /// quarantined. A step of no chunks keeps its place.
    pub fn scrub_step(&self, max_chunks: usize) -> Result<ScrubReport, Error> {
        if max_chunks == 0 {
            return Ok(ScrubReport::default());
        }
        let mut slice: Vec<_> = {
            let state = self.inner.state()?;
            let from = state.scrub_cursor.map_or(Bound::Unbounded, Bound::Excluded);
            state
                .index
                .chunk_ids((from, Bound::Unbounded))
                .take(max_chunks.saturating_add(1))
                .collect()
        };
        let mut report = ScrubReport {
            completed_pass: slice.len() <= max_chunks,
            ..ScrubReport::default()
        };
        slice.truncate(max_chunks);
        for id in &slice {
            report.chunks_checked += 1;
            let locate = |index: &BlobIndex| index.chunk(id);
            let verify = |frame: &[u8]| verified_chunk(frame, id).map(drop);
            if let Checked::Unsound { frame, mut state } = self.read_verified(locate, verify)? {
                self.quarantine(&mut state, id, &frame)?;
                report.corrupt_chunks.push(hex(id));
            }
        }
        self.inner.state()?.scrub_cursor = if report.completed_pass {
            None
        } else {
            slice.last().copied()
        };
        Ok(report)
    }

    /// Whether every chunk of `blob` is present and verifies (for an
    /// overlay: in it, or in the store beneath it, which it never writes).
    pub fn verify(&self, blob: BlobId) -> Result<bool, Error> {
        self.verified(blob, true)
    }

    fn verified(&self, blob: BlobId, quarantine: bool) -> Result<bool, Error> {
        if let Some(under) = self.beneath(blob)? {
            return under.verified(blob, false);
        }
        let record = self.object(blob)?;
        for chunk in &record.chunks {
            match self.checked_chunk(chunk, quarantine) {
                Ok(_) => {}
                Err(Error::ChunkCorrupt { .. }) => return Ok(false),
                Err(error) => return Err(error),
            }
        }
        Ok(true)
    }
}
