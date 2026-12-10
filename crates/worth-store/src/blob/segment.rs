//! Blob segments: the append-only files every chunk and object record
//! lives in.
//!
//! A segment `blobs/segments/<id>.seg` is a sequence of frames (see
//! `frame`), each a body whose first byte is its kind:
//!
//! | kind | body                                                          |
//! |------|---------------------------------------------------------------|
//! | 1    | header: magic `WRSTSEG1` and the segment id `u64`; always first |
//! | 2    | chunk: its id (the SHA-256 of its bytes) and its bytes         |
//! | 3    | object: the blob id, the committing lease `u64`, its record    |
//!
//! Writers append whole batches of frames to the one active segment and
//! sync it once per batch; it rolls to a fresh segment past the configured
//! size, and a sealed segment is never written again. A chunk is stored once
//! wherever it lives: the index (see `index`) maps it to its frame.

use crate::blob::frame::{decode, encode, FRAME_OVERHEAD};
use crate::blob::object::ObjectRecord;
use crate::blob::{sha256, BlobId, ChunkId, LeaseId};
use crate::little_endian::LeReader;
use crate::Error;

pub(crate) const SEGMENTS_DIR: &str = "blobs/segments";
const MAGIC: &[u8; 8] = b"WRSTSEG1";
const KIND_HEADER: u8 = 1;
const KIND_CHUNK: u8 = 2;
const KIND_OBJECT: u8 = 3;

/// The bytes of a segment's header frame.
pub(crate) const HEADER_BYTES: u64 = FRAME_OVERHEAD + 1 + 8 + 8;

/// The bytes a chunk frame adds around the chunk's own bytes.
pub(crate) const CHUNK_FRAME_OVERHEAD: u64 = FRAME_OVERHEAD + 1 + 32;

/// Where one frame lies: its segment, its offset and its whole length.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Location {
    pub(crate) segment: u64,
    pub(crate) offset: u64,
    pub(crate) len: u64,
}

impl Location {
    pub(crate) fn end(self) -> u64 {
        self.offset + self.len
    }
}

pub(crate) fn segment_name(segment: u64) -> String {
    format!("{SEGMENTS_DIR}/{segment:016x}.seg")
}

pub(crate) fn index_name(segment: u64) -> String {
    format!("{SEGMENTS_DIR}/{segment:016x}.idx")
}

/// A segment file's id and whether it is the segment (not its index).
pub(crate) fn parse_file(file: &str) -> Option<(u64, bool)> {
    let (stem, extension) = file.split_once('.')?;
    let segment = (stem.len() == 16)
        .then(|| u64::from_str_radix(stem, 16).ok())
        .flatten()?;
    match extension {
        "seg" => Some((segment, true)),
        "idx" => Some((segment, false)),
        _ => None,
    }
}

pub(crate) fn header_frame(segment: u64) -> Result<Vec<u8>, Error> {
    encode(KIND_HEADER, &[MAGIC, &segment.to_le_bytes()])
}

pub(crate) fn chunk_frame(id: &ChunkId, bytes: &[u8]) -> Result<Vec<u8>, Error> {
    encode(KIND_CHUNK, &[id, bytes])
}

pub(crate) fn object_frame(
    blob: BlobId,
    lease: LeaseId,
    record: &ObjectRecord,
) -> Result<Vec<u8>, Error> {
    encode(
        KIND_OBJECT,
        &[
            &blob.to_bytes(),
            &lease.get().to_le_bytes(),
            &record.encode()?,
        ],
    )
}

/// A whole segment frame, decoded: the one place frame bodies are read.
pub(crate) enum Frame<'a> {
    Header(u64),
    Chunk {
        id: ChunkId,
        bytes: &'a [u8],
    },
    /// A blob's object record, and the lease whose commit wrote it.
    Object {
        blob: BlobId,
        lease: LeaseId,
        record: ObjectRecord,
    },
}

impl<'a> Frame<'a> {
    /// What a whole frame's `kind` and `body` hold; `None` for a body its
    /// kind does not accept.
    pub(crate) fn parse(kind: u8, body: &'a [u8]) -> Option<Self> {
        match kind {
            KIND_HEADER => {
                let mut reader = LeReader::new("segment header", body);
                reader.expect(MAGIC, "not a WRSTSEG1 segment").ok()?;
                let segment = reader.u64().ok()?;
                reader.end().ok()?;
                Some(Self::Header(segment))
            }
            KIND_CHUNK => {
                let (id, bytes) = body.split_first_chunk::<32>()?;
                Some(Self::Chunk { id: *id, bytes })
            }
            KIND_OBJECT => {
                let (blob, rest) = body.split_first_chunk::<32>()?;
                let (lease, record) = rest.split_first_chunk::<8>()?;
                let mut reader = LeReader::new("blob object", record);
                Some(Self::Object {
                    blob: BlobId::from_bytes(*blob),
                    lease: LeaseId::new(u64::from_le_bytes(*lease)),
                    record: ObjectRecord::decode(&mut reader).ok()?,
                })
            }
            _ => None,
        }
    }

    /// `bytes` as exactly one whole frame whose CRC32C matches.
    pub(crate) fn decode(bytes: &'a [u8]) -> Option<Self> {
        let (kind, body) = decode(bytes)?;
        Self::parse(kind, body)
    }
}

/// The chunk's bytes, when `frame` is a whole chunk frame for `id` whose
/// bytes still hash to it.
pub(crate) fn verified_chunk(frame: &[u8], id: &ChunkId) -> Option<Vec<u8>> {
    let Frame::Chunk { id: named, bytes } = Frame::decode(frame)? else {
        return None;
    };
    (named == *id && sha256(bytes) == *id).then(|| bytes.to_vec())
}

/// The object record, when `frame` is a whole object frame for `blob`.
pub(crate) fn verified_object(frame: &[u8], blob: BlobId) -> Option<ObjectRecord> {
    let Frame::Object {
        blob: named,
        record,
        ..
    } = Frame::decode(frame)?
    else {
        return None;
    };
    (named == blob).then_some(record)
}

/// A chunk's own bytes, from the length of its frame.
pub(crate) fn chunk_payload(at: Location) -> u64 {
    at.len.saturating_sub(CHUNK_FRAME_OVERHEAD)
}
