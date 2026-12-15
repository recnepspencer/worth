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
//! | 20     | kind (`1`: record, `2`: cluster v1)      |
//! | 21..24 | zero                                    |

use worth_id::{u32_to_usize, usize_to_u64, HomeId};

use crate::crc32c::checksum;
use crate::kernel::{frame_spans, FRAME_HEADER_BYTES, MAX_FRAME_PAYLOAD};
use crate::little_endian::{LeReader, LeWriter};
use crate::Error;

const SEGMENT_MAGIC: &[u8; 8] = b"WRSTWAL1";
pub(crate) const SEGMENT_HEADER_BYTES: usize = 40;
const KIND_RECORD: u8 = 1;
pub(crate) const CLUSTER_FRAME: u8 = 2;
/// The artifact a frame header's read errors name.
const FRAME_NAME: &str = "WAL frame header";

/// The largest record payload a frame carries.
const MAX_RECORD_BYTES: usize = MAX_FRAME_PAYLOAD;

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

/// A record payload one frame can carry: at most [`MAX_RECORD_BYTES`], so
/// its length fits the header's `u32` length field.
#[derive(Clone, Copy)]
pub(crate) struct RecordPayload<'a> {
    bytes: &'a [u8],
    /// The epoch the frame carries instead of the log's own: a cluster
    /// term, or the source epoch of a record a replica imports.
    epoch: Option<u32>,
    kind: u8,
    declared_len: u32,
}

impl<'a> RecordPayload<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Result<Self, Error> {
        let too_large = || Error::TooLarge {
            bytes: usize_to_u64(bytes.len()),
            limit: usize_to_u64(MAX_RECORD_BYTES),
        };
        if bytes.len() > MAX_RECORD_BYTES {
            return Err(too_large());
        }
        let declared_len = u32::try_from(bytes.len()).map_err(|_| too_large())?;
        Ok(Self {
            bytes,
            epoch: None,
            kind: KIND_RECORD,
            declared_len,
        })
    }

    pub(crate) fn clustered(bytes: &'a [u8], epoch: u32) -> Result<Self, Error> {
        Ok(Self {
            epoch: Some(epoch),
            kind: CLUSTER_FRAME,
            ..Self::new(bytes)?
        })
    }

    /// A replicated record, re-framed exactly as its source wrote it.
    pub(crate) fn imported(bytes: &'a [u8], epoch: u32) -> Result<Self, Error> {
        Ok(Self {
            epoch: Some(epoch),
            ..Self::new(bytes)?
        })
    }

    pub(super) fn is_cluster(self) -> bool {
        self.kind == CLUSTER_FRAME
    }

    /// The bytes the encoded frame occupies.
    pub(super) fn frame_len(self) -> usize {
        FRAME_HEADER_BYTES + self.bytes.len()
    }
}

/// Appends one record frame to `out`.
pub(super) fn encode_frame(out: &mut Vec<u8>, lsn: u64, epoch: u32, payload: RecordPayload<'_>) {
    let [s0, s1, s2, s3, s4, s5, s6, s7] = lsn.to_le_bytes();
    let [e0, e1, e2, e3] = payload.epoch.unwrap_or(epoch).to_le_bytes();
    let fields = [
        s0,
        s1,
        s2,
        s3,
        s4,
        s5,
        s6,
        s7,
        e0,
        e1,
        e2,
        e3,
        payload.kind,
        0,
        0,
        0,
    ];
    let crc = checksum(&[&fields, payload.bytes]);
    out.extend_from_slice(&payload.declared_len.to_le_bytes());
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&fields);
    out.extend_from_slice(payload.bytes);
}

/// The fields of one frame header.
struct FrameHeader {
    declared_len: u32,
    recorded_crc: u32,
    /// Bytes `8..24`, which the CRC32C covers ahead of the payload.
    covered: [u8; 16],
    lsn: u64,
    epoch: u32,
    kind: u8,
    reserved: [u8; 3],
}

impl FrameHeader {
    /// The header at the front of `frame` and the bytes after it; a frame
    /// shorter than a header is [`Error::Corrupt`].
    fn parse(frame: &[u8]) -> Result<(Self, &[u8]), Error> {
        let mut reader = LeReader::new(FRAME_NAME, frame);
        let declared_len = reader.u32()?;
        let recorded_crc = reader.u32()?;
        let covered = reader.array()?;
        let mut fields = LeReader::new(FRAME_NAME, &covered);
        let (lsn, epoch, kind, reserved) =
            (fields.u64()?, fields.u32()?, fields.u8()?, fields.array()?);
        fields.end()?;
        let header = Self {
            declared_len,
            recorded_crc,
            covered,
            lsn,
            epoch,
            kind,
            reserved,
        };
        Ok((header, reader.rest()))
    }

    fn checksum_matches(&self, payload: &[u8]) -> bool {
        self.recorded_crc == checksum(&[&self.covered, payload])
    }
}

/// One whole, checksummed frame of a segment.
pub(crate) struct DecodedFrame<'a> {
    pub(crate) lsn: u64,
    pub(crate) epoch: u32,
    pub(crate) payload: &'a [u8],
}

/// The valid prefix of one segment.
pub(crate) struct SegmentFrames<'a> {
    pub(crate) frames: Vec<DecodedFrame<'a>>,
    /// The byte offset just past the last valid frame.
    pub(crate) valid_end: usize,
    /// Steps the verified span scan took; at most `frames + 1`.
    pub(crate) scan_steps: usize,
}

/// No tail repair is legal on a promised range.
pub(crate) fn strict_frame(
    bytes: &[u8],
    lsn: u64,
    min_epoch: u32,
    max_epoch: u32,
) -> Result<DecodedFrame<'_>, Error> {
    strict_kind(bytes, lsn, min_epoch, max_epoch, KIND_RECORD)
}

pub(crate) fn strict_kind(
    bytes: &[u8],
    lsn: u64,
    min_epoch: u32,
    max_epoch: u32,
    kind: u8,
) -> Result<DecodedFrame<'_>, Error> {
    let spans = frame_spans(bytes, 0);
    if spans.ends.as_slice() != [bytes.len()] {
        return Err(Error::ArchiveDiverged);
    }
    let (header, payload) = FrameHeader::parse(bytes)?;
    if !header.valid(payload, lsn, min_epoch, max_epoch, kind) {
        return Err(Error::ArchiveDiverged);
    }
    Ok(DecodedFrame {
        lsn,
        epoch: header.epoch,
        payload,
    })
}

impl FrameHeader {
    fn valid(&self, payload: &[u8], lsn: u64, min_epoch: u32, max_epoch: u32, kind: u8) -> bool {
        self.checksum_matches(payload)
            && self.kind == kind
            && self.reserved == [0; 3]
            && self.lsn == lsn
            && (min_epoch..=max_epoch).contains(&self.epoch)
    }
}

/// The frames of a segment whose LSNs continue from `next_lsn` and whose
/// epochs never decrease from `min_epoch` nor pass `max_epoch`. Decoding
/// stops at the first frame that fails any check: a torn or corrupt tail.
pub(crate) fn decode_frames(
    bytes: &[u8],
    next_lsn: u64,
    min_epoch: u32,
    max_epoch: u32,
    clustered: bool,
) -> Result<SegmentFrames<'_>, Error> {
    let spans = frame_spans(bytes, SEGMENT_HEADER_BYTES);
    let mut frames = Vec::with_capacity(spans.ends.len());
    let (mut start, mut lsn, mut epoch_floor) = (SEGMENT_HEADER_BYTES, next_lsn, min_epoch);
    for &end in &spans.ends {
        // `frame_spans` proves each span lies inside `bytes` and holds a
        // whole header, so a span that does not reads as the torn tail.
        let Some((header, payload_bytes)) = bytes
            .get(start..end)
            .and_then(|frame| FrameHeader::parse(frame).ok())
        else {
            break;
        };
        let kind = if clustered {
            CLUSTER_FRAME
        } else {
            KIND_RECORD
        };
        if header.kind != kind && header.checksum_matches(payload_bytes) {
            return Err(Error::corrupt(
                FRAME_NAME,
                usize_to_u64(start),
                "frame kind disagrees with store role",
            ));
        }
        let well_formed = header.valid(payload_bytes, lsn, epoch_floor, max_epoch, kind);
        if !well_formed {
            break;
        }
        frames.push(DecodedFrame {
            lsn: header.lsn,
            epoch: header.epoch,
            payload: payload_bytes,
        });
        (start, lsn, epoch_floor) = (end, lsn.saturating_add(1), header.epoch);
    }
    Ok(SegmentFrames {
        frames,
        valid_end: start,
        scan_steps: spans.steps,
    })
}

/// Whether a frame whose checksum verifies carries an epoch newer than the
/// one the manifest reserved: evidence the reservation was not durable before
/// the frame was written.
pub(crate) fn frame_epoch_beyond(bytes: &[u8], at: usize, max_epoch: u32) -> bool {
    let Some((header, rest)) = bytes
        .get(at..)
        .and_then(|frame| FrameHeader::parse(frame).ok())
    else {
        return false;
    };
    let Some(payload) = rest.get(..u32_to_usize(header.declared_len)) else {
        return false;
    };
    header.checksum_matches(payload) && header.epoch > max_epoch
}
