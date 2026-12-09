//! Incremental scrubbing: re-hash a bounded slice of chunks per step.

use crate::blob::gc::chunk_ids;
use crate::blob::{fanout_name, hex, sha256, BlobStore, CHUNKS_DIR};
use crate::media::read_all;
use crate::{BlobId, Error};

/// What one scrub step checked and found.
// v2-guard: plain-data
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ScrubReport {
    pub chunks_checked: u64,
    /// Chunks whose bytes no longer hash to their names; each was quarantined.
    pub corrupt_chunks: Vec<String>,
    /// Whether this step reached the last chunk; the next starts over.
    pub completed_pass: bool,
}

impl BlobStore {
    /// Re-hashes up to `max_chunks` chunks after where the last step
    /// stopped, quarantining any that bit rot has changed. A step of no
    /// chunks keeps its place.
    pub fn scrub_step(&self, max_chunks: usize) -> Result<ScrubReport, Error> {
        if max_chunks == 0 {
            return Ok(ScrubReport::default());
        }
        let media = self.inner.media.as_ref();
        let cursor = self.inner.state().scrub_cursor.clone();
        let ids = chunk_ids(media)?;
        let start = cursor.map_or(0, |last| ids.partition_point(|id| hex(id) <= last));
        let mut report = ScrubReport::default();
        let mut last = None;
        for id in ids.iter().skip(start).take(max_chunks) {
            last = Some(hex(id));
            let bytes = match read_all(media, &fanout_name(CHUNKS_DIR, id)) {
                Ok(bytes) => bytes,
                Err(Error::NotFound { .. }) => continue,
                Err(error) => return Err(error),
            };
            report.chunks_checked += 1;
            if sha256(&bytes) != *id {
                self.quarantine(id, &bytes)?;
                report.corrupt_chunks.push(hex(id));
            }
        }
        report.completed_pass = start.saturating_add(max_chunks) >= ids.len();
        self.inner.state().scrub_cursor = if report.completed_pass { None } else { last };
        Ok(report)
    }

    /// Whether every chunk of `blob` is present and hashes to its name.
    pub fn verify(&self, blob: BlobId) -> Result<bool, Error> {
        let record = self.object(blob)?;
        for chunk in &record.chunks {
            match self.read_chunk(chunk) {
                Ok(_) => {}
                Err(Error::ChunkCorrupt { .. }) => return Ok(false),
                Err(error) => return Err(error),
            }
        }
        Ok(true)
    }
}
