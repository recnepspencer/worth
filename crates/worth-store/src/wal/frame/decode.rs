//! Reading frames back: one record at a time, a chunked record only once
//! the verified reassembly kernel admits its whole sequence.

use std::borrow::Cow;

use crate::blob::sha256;
use worth_id::usize_to_u64;

use super::{FRAME_NAME, SEGMENT_HEADER_BYTES};
use crate::crc32c::checksum;
use crate::kernel::{
    chunk_step, frame_role, frame_spans, ChunkFrame, ChunkStep, FrameRole, PendingChunks,
};
use crate::little_endian::LeReader;
use crate::Error;

/// The fields of one frame header.
struct FrameHeader {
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
        let _declared_len = reader.u32()?;
        let recorded_crc = reader.u32()?;
        let covered = reader.array()?;
        let mut fields = LeReader::new(FRAME_NAME, &covered);
        let (lsn, epoch, kind, reserved) =
            (fields.u64()?, fields.u32()?, fields.u8()?, fields.array()?);
        fields.end()?;
        let header = Self {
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

/// One whole, checksummed record of a segment: a single frame's payload, or
/// a chunked record reassembled and checked against its SHA-256.
pub(crate) struct DecodedRecord<'a> {
    pub(crate) lsn: u64,
    pub(crate) epoch: u32,
    pub(crate) payload: Cow<'a, [u8]>,
    /// The offset just past the record's last frame.
    pub(crate) wire_end: usize,
}

/// The valid prefix of one segment.
pub(crate) struct SegmentFrames<'a> {
    pub(crate) frames: Vec<DecodedRecord<'a>>,
    /// The byte offset just past the last whole record.
    pub(crate) valid_end: usize,
    /// Physical frame spans the verified scan found: a chunked record counts
    /// each of its frames, a torn or failing tail its whole spans too.
    pub(crate) spans: usize,
    /// Steps the verified span scan took; at most `spans + 1`.
    pub(crate) scan_steps: usize,
}

/// What the next record must be.
#[derive(Clone, Copy)]
struct Expect {
    lsn: u64,
    min_epoch: u32,
    max_epoch: u32,
    clustered: bool,
}

/// A chunk sequence being reassembled.
struct Partial {
    state: PendingChunks,
    bytes: Vec<u8>,
}

/// The record whose first frame starts at `start`, consuming its frame ends
/// from `ends`. `None` when the frames there are torn or fail any check: the
/// valid prefix ends at `start`. A checksummed frame of a kind the store's
/// role never writes also ends it here; [`decode_frames`] then refuses it
/// wherever in the checksummed tail it lies.
fn read_record<'a>(
    bytes: &'a [u8],
    start: usize,
    ends: &mut std::slice::Iter<'_, usize>,
    expect: Expect,
) -> Option<DecodedRecord<'a>> {
    let mut at = start;
    let mut partial: Option<Partial> = None;
    for &end in ends.by_ref() {
        // `frame_spans` proves each span lies inside `bytes` and holds a
        // whole header, so a span that does not reads as the torn tail.
        let (header, payload) = bytes
            .get(at..end)
            .and_then(|frame| FrameHeader::parse(frame).ok())?;
        if !header.checksum_matches(payload) {
            return None;
        }
        let role = frame_role(header.kind, expect.clustered)?;
        let opens = partial.is_none();
        if header.reserved != [0; 3]
            || (opens
                && (header.lsn != expect.lsn
                    || !(expect.min_epoch..=expect.max_epoch).contains(&header.epoch)))
        {
            return None;
        }
        if role == FrameRole::Single {
            if !opens {
                return None;
            }
            return Some(DecodedRecord {
                lsn: header.lsn,
                epoch: header.epoch,
                payload: Cow::Borrowed(payload),
                wire_end: end,
            });
        }
        let (frame, slice, digest) = chunk_frame(role, &header, payload)?;
        match chunk_step(partial.as_ref().map(|p| p.state), frame) {
            ChunkStep::Reject => return None,
            ChunkStep::Pending(state) => {
                let partial = partial.get_or_insert_with(|| Partial {
                    state,
                    // A forged length allocates no more than the segment holds.
                    bytes: Vec::with_capacity(
                        usize::try_from(state.total_len)
                            .unwrap_or(usize::MAX)
                            .min(bytes.len().saturating_sub(at)),
                    ),
                });
                partial.state = state;
                partial.bytes.extend_from_slice(slice);
            }
            ChunkStep::Complete => {
                let Partial {
                    bytes: mut whole, ..
                } = partial.take()?;
                whole.extend_from_slice(slice);
                if sha256(&whole) != digest {
                    return None;
                }
                return Some(DecodedRecord {
                    lsn: header.lsn,
                    epoch: header.epoch,
                    payload: Cow::Owned(whole),
                    wire_end: end,
                });
            }
        }
        at = end;
    }
    None
}

/// The prefix fields and slice of one checksummed chunk frame, with the
/// record's SHA-256 when it is the `End`.
fn chunk_frame<'a>(
    role: FrameRole,
    header: &FrameHeader,
    payload: &'a [u8],
) -> Option<(ChunkFrame, &'a [u8], [u8; 32])> {
    let mut reader = LeReader::new(FRAME_NAME, payload);
    let (total_len, total_chunks) = if role == FrameRole::Begin {
        (reader.u64().ok()?, reader.u32().ok()?)
    } else {
        (0, 0)
    };
    let index = reader.u32().ok()?;
    let digest = if role == FrameRole::End {
        reader.array().ok()?
    } else {
        [0; 32]
    };
    let slice = reader.rest();
    let frame = ChunkFrame {
        role,
        lsn: header.lsn,
        epoch: header.epoch,
        index,
        slice_len: usize_to_u64(slice.len()),
        total_len,
        total_chunks,
    };
    Some((frame, slice, digest))
}

/// The records of a segment whose LSNs continue from `next_lsn` and whose
/// epochs never decrease from `min_epoch` nor pass `max_epoch`. Decoding
/// stops at the first record that fails any check: a torn or corrupt tail,
/// including a chunk sequence that never reached its `End`. A checksummed
/// frame of a kind the store's role never writes is [`Error::Corrupt`]
/// wherever it lies up to the first torn or failing frame, even behind a
/// broken chunk sequence: it is never cut away as a torn tail.
pub(crate) fn decode_frames(
    bytes: &[u8],
    next_lsn: u64,
    min_epoch: u32,
    max_epoch: u32,
    clustered: bool,
) -> Result<SegmentFrames<'_>, Error> {
    let spans = frame_spans(bytes, SEGMENT_HEADER_BYTES.min(bytes.len()));
    let mut frames = Vec::with_capacity(spans.ends.len());
    let mut ends = spans.ends.iter();
    let mut expect = Expect {
        lsn: next_lsn,
        min_epoch,
        max_epoch,
        clustered,
    };
    let mut valid_end = SEGMENT_HEADER_BYTES;
    while let Some(record) = read_record(bytes, valid_end, &mut ends, expect) {
        valid_end = record.wire_end;
        expect.lsn = expect.lsn.saturating_add(1);
        expect.min_epoch = record.epoch;
        frames.push(record);
    }
    let foreign = checksummed_tail(bytes, valid_end, |start, header| {
        frame_role(header.kind, clustered)
            .is_none()
            .then_some(start)
    });
    if let Some(at) = foreign {
        return Err(Error::corrupt(
            FRAME_NAME,
            usize_to_u64(at),
            "frame kind disagrees with store role",
        ));
    }
    Ok(SegmentFrames {
        frames,
        valid_end,
        spans: spans.ends.len(),
        scan_steps: spans.steps,
    })
}

/// The one standalone record `bytes` holds exactly. No tail repair is legal
/// on a promised range, so anything else is [`Error::ArchiveDiverged`].
pub(crate) fn strict_record(
    bytes: &[u8],
    lsn: u64,
    min_epoch: u32,
    max_epoch: u32,
) -> Result<DecodedRecord<'_>, Error> {
    strict_record_kind(bytes, lsn, min_epoch, max_epoch, false)
}

/// The one record of the given role `bytes` holds exactly.
pub(crate) fn strict_record_kind(
    bytes: &[u8],
    lsn: u64,
    min_epoch: u32,
    max_epoch: u32,
    clustered: bool,
) -> Result<DecodedRecord<'_>, Error> {
    let spans = frame_spans(bytes, 0);
    let mut ends = spans.ends.iter();
    let expect = Expect {
        lsn,
        min_epoch,
        max_epoch,
        clustered,
    };
    match read_record(bytes, 0, &mut ends, expect) {
        Some(record) if record.wire_end == bytes.len() && ends.next().is_none() => Ok(record),
        _ => Err(Error::ArchiveDiverged),
    }
}

/// Whether any checksummed frame from `at` on, up to the first torn or
/// failing one, carries an epoch newer than the one the manifest reserved:
/// evidence the reservation was not durable before the frame was written.
/// Every frame counts, so a `Cont` or `End` cannot hide an unreserved epoch
/// behind a `Begin` that carries a reserved one.
pub(crate) fn frame_epoch_beyond(bytes: &[u8], at: usize, max_epoch: u32) -> bool {
    checksummed_tail(bytes, at, |_, header| {
        (header.epoch > max_epoch).then_some(())
    })
    .is_some()
}

/// The first `found` of `visit` over the checksummed frames from `at` on, up
/// to the first torn or failing one: the frames a crash may have left whole
/// past the valid prefix, which the store's laws still bind.
fn checksummed_tail<T>(
    bytes: &[u8],
    at: usize,
    mut visit: impl FnMut(usize, &FrameHeader) -> Option<T>,
) -> Option<T> {
    if at > bytes.len() {
        return None;
    }
    let spans = frame_spans(bytes, at);
    let mut start = at;
    for &end in &spans.ends {
        let (header, payload) = bytes
            .get(start..end)
            .and_then(|frame| FrameHeader::parse(frame).ok())?;
        if !header.checksum_matches(payload) {
            return None;
        }
        if let Some(found) = visit(start, &header) {
            return Some(found);
        }
        start = end;
    }
    None
}
