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
//! | 20     | kind (`1`: record)                      |
//! | 21..24 | zero                                    |

use worth_id::HomeId;

use crate::crc32c::checksum;
use crate::kernel::{frame_spans, FRAME_HEADER_BYTES, MAX_FRAME_PAYLOAD};
use crate::little_endian::{LeReader, LeWriter};
use crate::Error;

pub(crate) const SEGMENT_MAGIC: &[u8; 8] = b"WRSTWAL1";
pub(crate) const SEGMENT_HEADER_BYTES: usize = 40;
const KIND_RECORD: u8 = 1;

/// The largest record payload a frame carries.
pub(crate) const MAX_RECORD_BYTES: usize = MAX_FRAME_PAYLOAD;

pub(crate) fn encode_segment_header(home: HomeId, first_lsn: u64) -> Vec<u8> {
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
    bytes.len() < SEGMENT_HEADER_BYTES
        || (bytes.len() == SEGMENT_HEADER_BYTES && LeReader::checked("", &bytes[..36]).is_err())
}

/// The first LSN a segment header names, after checking it belongs to `home`.
pub(crate) fn decode_segment_header(name: &str, bytes: &[u8], home: HomeId) -> Result<u64, Error> {
    if bytes.len() < SEGMENT_HEADER_BYTES {
        return Err(Error::corrupt(name, 0, "segment header is torn"));
    }
    let mut reader = LeReader::checked(name, &bytes[..36])?;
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

/// Appends one record frame to `out`.
pub(crate) fn encode_frame(out: &mut Vec<u8>, lsn: u64, epoch: u32, payload: &[u8]) {
    let mut fields = [0_u8; 16];
    fields[..8].copy_from_slice(&lsn.to_le_bytes());
    fields[8..12].copy_from_slice(&epoch.to_le_bytes());
    fields[12] = KIND_RECORD;
    let crc = checksum(&[&fields, payload]);
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&fields);
    out.extend_from_slice(payload);
}

pub(crate) fn frame_len(payload: usize) -> usize {
    FRAME_HEADER_BYTES + payload
}

/// One whole, checksummed frame of a segment.
pub(crate) struct DecodedFrame {
    pub(crate) lsn: u64,
    pub(crate) epoch: u32,
    pub(crate) payload: std::ops::Range<usize>,
}

/// The valid prefix of one segment.
pub(crate) struct SegmentFrames {
    pub(crate) frames: Vec<DecodedFrame>,
    /// The byte offset just past the last valid frame.
    pub(crate) valid_end: usize,
    /// Steps the verified span scan took; at most `frames + 1`.
    pub(crate) scan_steps: usize,
}

/// The frames of a segment whose LSNs continue from `next_lsn` and whose
/// epochs never decrease from `min_epoch` nor pass `max_epoch`. Decoding
/// stops at the first frame that fails any check: a torn or corrupt tail.
pub(crate) fn decode_frames(
    bytes: &[u8],
    next_lsn: u64,
    min_epoch: u32,
    max_epoch: u32,
) -> SegmentFrames {
    let spans = frame_spans(bytes, SEGMENT_HEADER_BYTES);
    let mut frames = Vec::with_capacity(spans.ends.len());
    let (mut start, mut lsn, mut epoch_floor) = (SEGMENT_HEADER_BYTES, next_lsn, min_epoch);
    for &end in &spans.ends {
        let header = &bytes[start..start + FRAME_HEADER_BYTES];
        let payload = start + FRAME_HEADER_BYTES..end;
        let recorded = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
        let frame_lsn = u64::from_le_bytes(header[8..16].try_into().expect("eight bytes"));
        let epoch = u32::from_le_bytes(header[16..20].try_into().expect("four bytes"));
        let well_formed = recorded == checksum(&[&header[8..24], &bytes[payload.clone()]])
            && header[20] == KIND_RECORD
            && header[21..24] == [0, 0, 0]
            && frame_lsn == lsn
            && (epoch_floor..=max_epoch).contains(&epoch);
        if !well_formed {
            break;
        }
        frames.push(DecodedFrame {
            lsn: frame_lsn,
            epoch,
            payload,
        });
        (start, lsn, epoch_floor) = (end, lsn + 1, epoch);
    }
    SegmentFrames {
        frames,
        valid_end: start,
        scan_steps: spans.steps,
    }
}

/// Whether a frame whose checksum verifies carries an epoch newer than the
/// one the manifest reserved: evidence the reservation was not durable before
/// the frame was written.
pub(crate) fn frame_epoch_beyond(bytes: &[u8], at: usize, max_epoch: u32) -> bool {
    let Some(header) = bytes.get(at..at + FRAME_HEADER_BYTES) else {
        return false;
    };
    let len = u32::from_le_bytes([header[0], header[1], header[2], header[3]]) as usize;
    let start = at + FRAME_HEADER_BYTES;
    let Some(payload) = start.checked_add(len).and_then(|end| bytes.get(start..end)) else {
        return false;
    };
    let recorded = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
    let epoch = u32::from_le_bytes(header[16..20].try_into().expect("four bytes"));
    recorded == checksum(&[&header[8..24], payload]) && epoch > max_epoch
}
