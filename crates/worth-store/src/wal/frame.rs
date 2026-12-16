//! The `WRSTWAL1` segment and frame layout.
//!
//! A segment starts with a 40-byte header: the magic `WRSTWAL1`, the home
//! id, the LSN of its first frame, a CRC32C of those fields and four zero
//! bytes. Frames follow back to back, each a 24-byte header and a payload:
//!
//! | bytes  | field                                   |
//! |--------|-----------------------------------------|
//! | 0..4   | payload length, little-endian `u32`     |
//! | 4..8   | CRC32C of bytes `8..24` and the payload |
//! | 8..16  | LSN                                     |
//! | 16..20 | recovery epoch the frame was written in |
//! | 20     | kind (see below)                        |
//! | 21..24 | zero                                    |
//!
//! A record of at most [`MAX_FRAME_PAYLOAD`] bytes is one frame of kind `1`
//! (`2` in a cluster voter's log). A longer record, up to
//! [`MAX_PROTOCOL_COMMIT_BYTES`], is cut into `4 MiB` slices written back to
//! back in one segment as `Begin, Cont*, End` frames under one `(lsn, epoch)`:
//! kinds `3, 4, 5` (`6, 7, 8` for a voter). `Begin` carries
//! `total_len: u64 || total_chunks: u32 || index: u32 (0)` ahead of slice 0,
//! `Cont` carries `index: u32` and `End` carries `index: u32 || sha256[32]`
//! (of the whole record) ahead of its slice. Each frame keeps its own CRC32C.

use std::borrow::Cow;

use crate::blob::sha256;
use worth_id::{u32_to_usize, usize_to_u64, HomeId};

use crate::crc32c::checksum;
use crate::kernel::{
    chunk_plan, ChunkPlan, FrameRole, FRAME_HEADER_BYTES, MAX_FRAME_PAYLOAD,
    MAX_PROTOCOL_COMMIT_BYTES, WAL_CHUNK_SLICE_BYTES,
};
use crate::little_endian::{LeReader, LeWriter};
use crate::Error;

mod decode;
pub(crate) use decode::{
    decode_frames, frame_epoch_beyond, strict_record, strict_record_kind, DecodedRecord,
};

const SEGMENT_MAGIC: &[u8; 8] = b"WRSTWAL1";
pub(crate) const SEGMENT_HEADER_BYTES: usize = 40;
const KIND_RECORD: u8 = 1;
/// The kind of a voter's single-frame record; its audit links name it.
pub(crate) const CLUSTER_FRAME: u8 = 2;
const KIND_CHUNK_BEGIN: u8 = 3;
const KIND_CHUNK_CONT: u8 = 4;
const KIND_CHUNK_END: u8 = 5;
const CLUSTER_CHUNK_BEGIN: u8 = 6;
const CLUSTER_CHUNK_CONT: u8 = 7;
const CLUSTER_CHUNK_END: u8 = 8;
/// The artifact a frame header's read errors name.
const FRAME_NAME: &str = "WAL frame header";
/// Room for the largest chunk frame: header, `Begin` prefix and one slice.
pub(crate) const CHUNK_SCRATCH_BYTES: usize = 4 * 1024 * 1024 + 64;

pub(super) fn encode_segment_header(home: HomeId, first_lsn: u64) -> Vec<u8> {
    let mut writer = LeWriter::with_capacity(SEGMENT_HEADER_BYTES);
    writer
        .bytes(SEGMENT_MAGIC)
        .bytes(&home.to_bytes())
        .u64(first_lsn);
    let mut bytes = writer.finish_with_crc();
    bytes.extend_from_slice(&[0; 4]);
    bytes
}

/// Whether a segment header is torn: short, or a header-only segment
/// failing its checksum. Only a crash while the segment was being created
/// leaves one: the header is synced before any frame lands, so a bad header
/// in front of frames (or any other bad header) is corruption.
pub(crate) fn segment_header_torn(bytes: &[u8]) -> bool {
    match segment_header(bytes) {
        None => true,
        Some(checked) => {
            bytes.len() == SEGMENT_HEADER_BYTES && LeReader::checked("", checked).is_err()
        }
    }
}

/// The first LSN a segment header names, after checking it belongs to `home`.
pub(crate) fn decode_segment_header(name: &str, bytes: &[u8], home: HomeId) -> Result<u64, Error> {
    let Some(checked) = segment_header(bytes) else {
        return Err(Error::corrupt(name, 0, "segment header is torn"));
    };
    let mut reader = LeReader::checked(name, checked)?;
    reader.expect(SEGMENT_MAGIC, "not a WRSTWAL1 segment")?;
    let found = HomeId::from_bytes(reader.array()?);
    if found != home {
        return Err(Error::ForeignHome {
            expected: home,
            found,
        });
    }
    let first = reader.u64()?;
    reader.end()?;
    if first == 0 {
        return Err(Error::corrupt(
            name,
            24,
            "segment first_lsn must be at least 1",
        ));
    }
    Ok(first)
}

/// The checksummed fields of a whole segment header (magic, home, first
/// LSN and their CRC32C), without its four zero bytes.
fn segment_header(bytes: &[u8]) -> Option<&[u8]> {
    let (header, _) = bytes.split_first_chunk::<SEGMENT_HEADER_BYTES>()?;
    let [checked @ .., _, _, _, _] = header;
    Some(checked)
}

/// A record admitted for the log: within its ceiling, and for one longer
/// than a frame, owned, planned and hashed before any lock is taken.
/// Only this module builds one, so no other module can emit a chunk frame.
pub(crate) struct ValidatedRecord<'a> {
    body: Body<'a>,
    /// The epoch the frames carry instead of the log's own: a cluster
    /// term, or the source epoch of a record a replica imports.
    epoch: Option<u32>,
    clustered: bool,
}

enum Body<'a> {
    Single {
        bytes: Cow<'a, [u8]>,
        declared_len: u32,
    },
    Chunked(ChunkedPayload),
}

/// The payload, plan and whole-record SHA-256 of a chunked record.
struct ChunkedPayload {
    bytes: Vec<u8>,
    plan: ChunkPlan,
    sha256: [u8; 32],
}

impl<'a> ValidatedRecord<'a> {
    /// A standalone record of at most `max_bytes` (and the protocol ceiling).
    pub(crate) fn new(bytes: Cow<'a, [u8]>, max_bytes: u64) -> Result<Self, Error> {
        Ok(Self {
            body: Body::admit(bytes, max_bytes)?,
            epoch: None,
            clustered: false,
        })
    }

    /// A voter's record, framed under `epoch` (its term).
    pub(crate) fn clustered(bytes: Cow<'a, [u8]>, epoch: u32) -> Result<Self, Error> {
        Ok(Self {
            body: Body::admit(bytes, MAX_PROTOCOL_COMMIT_BYTES)?,
            epoch: Some(epoch),
            clustered: true,
        })
    }

    /// A replicated record, re-framed exactly as its source wrote it.
    pub(crate) fn imported(bytes: Cow<'a, [u8]>, epoch: u32) -> Result<Self, Error> {
        Ok(Self {
            epoch: Some(epoch),
            ..Self::new(bytes, MAX_PROTOCOL_COMMIT_BYTES)?
        })
    }

    pub(super) fn is_cluster(&self) -> bool {
        self.clustered
    }

    /// The bytes the record occupies in its segment, over all its frames.
    pub(super) fn wire_len(&self) -> usize {
        match &self.body {
            Body::Single { bytes, .. } => FRAME_HEADER_BYTES.saturating_add(bytes.len()),
            Body::Chunked(chunked) => chunked.wire_len(),
        }
    }

    /// Moves the record out, leaving an empty single-frame record behind.
    pub(super) fn take(&mut self) -> Self {
        let empty = Body::Single {
            bytes: Cow::Borrowed(&[]),
            declared_len: 0,
        };
        Self {
            body: std::mem::replace(&mut self.body, empty),
            epoch: self.epoch,
            clustered: self.clustered,
        }
    }

    /// Stamps the record with `lsn` and the log's `epoch`: a single frame is
    /// encoded onto `out`, a chunked record is handed back for its own round.
    pub(super) fn stamp(self, lsn: u64, epoch: u32, out: &mut Vec<u8>) -> Option<ChunkedRecord> {
        let epoch = self.epoch.unwrap_or(epoch);
        match self.body {
            Body::Single {
                bytes,
                declared_len,
            } => {
                let fields =
                    covered_fields(lsn, epoch, chunk_kind(FrameRole::Single, self.clustered));
                let crc = checksum(&[&fields, &*bytes]);
                out.extend_from_slice(&declared_len.to_le_bytes());
                out.extend_from_slice(&crc.to_le_bytes());
                out.extend_from_slice(&fields);
                out.extend_from_slice(&bytes);
                None
            }
            Body::Chunked(payload) => Some(ChunkedRecord {
                lsn,
                epoch,
                clustered: self.clustered,
                payload,
            }),
        }
    }
}

/// Refuses a record longer than `max_bytes` or the protocol ceiling.
pub(crate) fn admit_len(len: usize, max_bytes: u64) -> Result<(), Error> {
    let bytes = usize_to_u64(len);
    let limit = max_bytes.min(MAX_PROTOCOL_COMMIT_BYTES);
    if bytes > limit {
        return Err(Error::TooLarge { bytes, limit });
    }
    Ok(())
}

impl<'a> Body<'a> {
    fn admit(bytes: Cow<'a, [u8]>, max_bytes: u64) -> Result<Self, Error> {
        admit_len(bytes.len(), max_bytes)?;
        let len = usize_to_u64(bytes.len());
        let Some(plan) = chunk_plan(len) else {
            // `chunk_plan` refuses only lengths within one frame here.
            let declared_len = u32::try_from(bytes.len()).map_err(|_| Error::TooLarge {
                bytes: len,
                limit: usize_to_u64(MAX_FRAME_PAYLOAD),
            })?;
            return Ok(Self::Single {
                bytes,
                declared_len,
            });
        };
        let digest = sha256(&bytes);
        Ok(Self::Chunked(ChunkedPayload {
            bytes: bytes.into_owned(),
            plan,
            sha256: digest,
        }))
    }
}

impl ChunkedPayload {
    fn wire_len(&self) -> usize {
        // The plan bounds the wire length by the protocol ceiling plus
        // headers, which every supported target's `usize` holds.
        usize::try_from(self.plan.wire_len).unwrap_or(usize::MAX)
    }
}

/// A chunked record stamped with its LSN and epoch, waiting in the tail
/// for a leader to stream its frames.
pub(crate) struct ChunkedRecord {
    lsn: u64,
    epoch: u32,
    clustered: bool,
    payload: ChunkedPayload,
}

impl ChunkedRecord {
    pub(crate) fn lsn(&self) -> u64 {
        self.lsn
    }

    pub(crate) fn wire_len(&self) -> usize {
        self.payload.wire_len()
    }

    pub(crate) fn chunks(&self) -> u32 {
        self.payload.plan.chunks
    }

    /// Replaces `out` with chunk frame `index` of the record.
    pub(crate) fn encode_chunk(&self, index: u32, out: &mut Vec<u8>) -> Result<(), Error> {
        let plan = self.payload.plan;
        let slice_bytes = usize::try_from(WAL_CHUNK_SLICE_BYTES).map_err(|_| Error::Exhausted)?;
        let start = u32_to_usize(index)
            .checked_mul(slice_bytes)
            .ok_or(Error::Exhausted)?;
        let end = start
            .saturating_add(slice_bytes)
            .min(self.payload.bytes.len());
        let slice = self.payload.bytes.get(start..end).ok_or_else(|| {
            Error::corrupt("wal tail", usize_to_u64(start), "chunk outside the record")
        })?;
        let mut prefix = LeWriter::with_capacity(36);
        let role = if index == 0 {
            prefix
                .u64(usize_to_u64(self.payload.bytes.len()))
                .u32(plan.chunks)
                .u32(0);
            FrameRole::Begin
        } else if index.checked_add(1) == Some(plan.chunks) {
            prefix.u32(index).bytes(&self.payload.sha256);
            FrameRole::End
        } else {
            prefix.u32(index);
            FrameRole::Cont
        };
        let prefix = prefix.finish();
        let declared_len = u32::try_from(prefix.len().saturating_add(slice.len()))
            .map_err(|_| Error::Exhausted)?;
        let fields = covered_fields(self.lsn, self.epoch, chunk_kind(role, self.clustered));
        let crc = checksum(&[&fields, &prefix, slice]);
        out.clear();
        out.extend_from_slice(&declared_len.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&fields);
        out.extend_from_slice(&prefix);
        out.extend_from_slice(slice);
        Ok(())
    }
}

fn chunk_kind(role: FrameRole, clustered: bool) -> u8 {
    match (role, clustered) {
        (FrameRole::Single, false) => KIND_RECORD,
        (FrameRole::Single, true) => CLUSTER_FRAME,
        (FrameRole::Begin, false) => KIND_CHUNK_BEGIN,
        (FrameRole::Cont, false) => KIND_CHUNK_CONT,
        (FrameRole::End, false) => KIND_CHUNK_END,
        (FrameRole::Begin, true) => CLUSTER_CHUNK_BEGIN,
        (FrameRole::Cont, true) => CLUSTER_CHUNK_CONT,
        (FrameRole::End, true) => CLUSTER_CHUNK_END,
    }
}

/// The bytes a record of `len` bytes occupies on the wire, over all its
/// frames: the bound on one record an archive or replica may carry.
pub(crate) fn max_wire_bytes(len: u64) -> u64 {
    chunk_plan(len).map_or_else(
        || usize_to_u64(FRAME_HEADER_BYTES).saturating_add(len),
        |plan| plan.wire_len,
    )
}

/// Header bytes `8..24`: LSN, epoch, kind and three zero bytes.
fn covered_fields(lsn: u64, epoch: u32, kind: u8) -> [u8; 16] {
    let [s0, s1, s2, s3, s4, s5, s6, s7] = lsn.to_le_bytes();
    let [e0, e1, e2, e3] = epoch.to_le_bytes();
    [
        s0, s1, s2, s3, s4, s5, s6, s7, e0, e1, e2, e3, kind, 0, 0, 0,
    ]
}
