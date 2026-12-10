//! The `WRSTLSE3` upload lease log: one append-only file per staging lease
//! that has flushed a batch.
//!
//! A lease log is a sequence of frames (see `frame`): a header (magic
//! `WRSTLSE3`, the lease id `u64`, its created epoch `u32`), then one refs
//! frame per flushed batch (a `u32` count and that many chunk ids). A
//! writer appends a batch's refs only once the segment frames they name
//! are synced, and syncs the log once per batch, so the log grows by 32
//! bytes per chunk and its valid prefix is always resumable. Replay stops
//! at the first frame that is short, fails its CRC32C or breaks the
//! grammar: everything from it on is a torn tail, cut off on open. Commit
//! and abort delete the log. A lease never owns its chunks: an identical
//! chunk may belong to a concurrent writer's blob.

use worth_id::usize_to_u64;

use crate::blob::frame::{encode, scan_at, Scanned};
use crate::blob::{ChunkId, LeaseId, CHUNK_BYTES, LEASES_DIR};
use crate::little_endian::LeReader;
use crate::{Error, Media};

const MAGIC: &[u8; 8] = b"WRSTLSE3";
const KIND_HEADER: u8 = 1;
const KIND_REFS: u8 = 2;

/// A lease's durable progress: the whole chunks its log records, in order.
#[derive(Clone)]
pub(crate) struct LeaseRecord {
    pub(crate) lease: LeaseId,
    /// The recovery epoch the lease was opened in.
    pub(crate) created_epoch: u32,
    pub(crate) chunks: Vec<ChunkId>,
}

impl LeaseRecord {
    pub(crate) fn new(lease: LeaseId, created_epoch: u32) -> Self {
        Self {
            lease,
            created_epoch,
            chunks: Vec::new(),
        }
    }

    /// Bytes held by `chunks`: every one is whole.
    pub(crate) fn len(&self) -> u64 {
        usize_to_u64(self.chunks.len()) * usize_to_u64(CHUNK_BYTES)
    }

    fn header_frame(&self) -> Result<Vec<u8>, Error> {
        encode(
            KIND_HEADER,
            &[
                MAGIC,
                &self.lease.get().to_le_bytes(),
                &self.created_epoch.to_le_bytes(),
            ],
        )
    }

    /// A whole log for these chunks followed by `more`: the header and one
    /// refs frame.
    pub(crate) fn compacted(&self, more: &[ChunkId]) -> Result<Vec<u8>, Error> {
        let mut log = self.header_frame()?;
        let mut all = self.chunks.clone();
        all.extend_from_slice(more);
        if !all.is_empty() {
            log.extend(refs_frame(&all)?);
        }
        Ok(log)
    }
}

pub(crate) fn lease_name(lease: LeaseId) -> String {
    format!("{LEASES_DIR}/{:016x}", lease.get())
}

pub(crate) fn parse_lease(file: &str) -> Option<LeaseId> {
    (file.len() == 16)
        .then(|| u64::from_str_radix(file, 16).ok())
        .flatten()
        .map(LeaseId::new)
}

pub(crate) fn refs_frame(chunks: &[ChunkId]) -> Result<Vec<u8>, Error> {
    let count = u32::try_from(chunks.len()).map_err(|_| Error::TooLarge {
        bytes: usize_to_u64(chunks.len()),
        limit: u64::from(u32::MAX),
    })?;
    encode(KIND_REFS, &[&count.to_le_bytes(), &chunks.concat()])
}

fn decode_header(body: &[u8]) -> Option<(LeaseId, u32)> {
    let mut reader = LeReader::new("lease header", body);
    reader.expect(MAGIC, "not a WRSTLSE3 lease").ok()?;
    let lease = LeaseId::new(reader.u64().ok()?);
    let epoch = reader.u32().ok()?;
    reader.end().ok()?;
    Some((lease, epoch))
}

fn decode_refs(body: &[u8]) -> Option<Vec<ChunkId>> {
    let mut reader = LeReader::new("lease refs", body);
    let count = reader.count(32).ok()?;
    let ids = (0..count)
        .map(|_| reader.array().ok())
        .collect::<Option<Vec<_>>>()?;
    reader.end().ok()?;
    Some(ids)
}

/// A replayed log: its record, its valid prefix and its whole length.
pub(crate) struct ReplayedLog {
    pub(crate) record: LeaseRecord,
    pub(crate) valid_len: u64,
    pub(crate) log_len: u64,
}

/// Replays `name`; `None` when its header is missing or corrupt.
pub(crate) fn replay(media: &dyn Media, name: &str) -> Result<Option<ReplayedLog>, Error> {
    let log_len = media.stat(name)?.unwrap_or(0);
    let Scanned::Whole { kind, body, end } = scan_at(media, name, 0, log_len)? else {
        return Ok(None);
    };
    let Some((lease, epoch)) = (kind == KIND_HEADER)
        .then(|| decode_header(&body))
        .flatten()
    else {
        return Ok(None);
    };
    let mut record = LeaseRecord::new(lease, epoch);
    let mut at = end;
    while let Scanned::Whole { kind, body, end } = scan_at(media, name, at, log_len)? {
        let Some(ids) = (kind == KIND_REFS).then(|| decode_refs(&body)).flatten() else {
            break;
        };
        record.chunks.extend(ids);
        at = end;
    }
    Ok(Some(ReplayedLog {
        record,
        valid_len: at,
        log_len,
    }))
}
