//! One recovery frame on the wire: its subject and coordinate, then its bytes.
//!
//! Inside a canonical redo member an extent chunk frame is its fixed chunk
//! header followed by a slice of its own record's redo bytes. The member
//! already carries that record, so the frame is written as its header and a
//! reference to the slice, and decoding restores the identical bytes. Each
//! record target's resulting digest is checked against the restored frame by
//! the member decoder, so a reference can never stand for different bytes.
//! An inline page frame, inside or outside a member, is written without its
//! longest zero run (`inline_page_gap`). Every other frame is written
//! literally.
use super::frame_coordinate::FrameBytes;
use super::inline_page_gap::{elide_zero_gap, restored_gap};
use super::*;
use crate::{DURABLE_EXTENT_FRAME_HEADER_BYTES, EXTENT_CHUNK_METADATA_BYTES};

/// The chunk header an extent chunk frame carries before its payload.
const EXTENT_CHUNK_HEADER_BYTES: usize =
    DURABLE_EXTENT_FRAME_HEADER_BYTES + EXTENT_CHUNK_METADATA_BYTES;

/// The redo record bytes of the canonical member a projection is encoded in,
/// by position in that projection's record roster.
#[derive(Clone, Copy)]
pub struct RedoMemberRecords<'r> {
    bytes: &'r dyn Fn(usize) -> Option<&'r [u8]>,
}

impl<'r> RedoMemberRecords<'r> {
    pub fn new(bytes: &'r dyn Fn(usize) -> Option<&'r [u8]>) -> Self {
        Self { bytes }
    }

    /// Total bytes carried across `roster_len` member records: an upper bound
    /// on cumulative `ChunkRecordSlice` payload bytes restored in one member.
    pub(super) fn slice_budget(self, roster_len: usize) -> Option<usize> {
        (0..roster_len).try_fold(0_usize, |total, index| {
            total.checked_add((self.bytes)(index).map_or(0, <[u8]>::len))
        })
    }

    /// The slice of `chunk`'s own record that a payload of `length` bytes
    /// carries, or `None` when the roster or record cannot supply it.
    fn chunk_slice(
        self,
        roster: &[PersistedRecordIdentity],
        chunk: ExtentChunkCoordinate,
        length: usize,
    ) -> Option<&'r [u8]> {
        let index = roster.iter().position(|record| *record == chunk.record())?;
        let record = (self.bytes)(index)?;
        if record.len() as u64 != chunk.logical_bytes() || length == 0 {
            return None;
        }
        let start = usize::try_from(chunk.logical_offset()).ok()?;
        record.get(start..start.checked_add(length)?)
    }
}

pub(super) fn write_frame(
    target: &mut Vec<u8>,
    frame: &PersistedPhysicalRecoveryFrame,
    roster: &[PersistedRecordIdentity],
    records: Option<RedoMemberRecords<'_>>,
    encoded_prefix_bytes: usize,
    used_gap_bytes: &mut usize,
) {
    if let Some(header) = records.and_then(|records| record_slice_header(frame, roster, records)) {
        let bytes = FrameBytes::ChunkRecordSlice;
        write_subject_coordinate(target, frame.subject, frame.coordinate, bytes);
        field(target, header);
    } else if let Some((gap, next_used)) = inline_page_zero_gap(frame).and_then(|gap| {
        let elided = frame.bytes().len() - gap.head.len() - gap.tail.len();
        let next_used = used_gap_bytes.checked_add(elided)?;
        (next_used <= super::inline_page_gap::gap_budget(encoded_prefix_bytes))
            .then_some((gap, next_used))
    }) {
        *used_gap_bytes = next_used;
        let bytes = FrameBytes::ZeroGap;
        write_subject_coordinate(target, frame.subject, frame.coordinate, bytes);
        field(target, gap.head);
        field(target, gap.tail);
    } else {
        let bytes = FrameBytes::Literal;
        write_subject_coordinate(target, frame.subject, frame.coordinate, bytes);
        field(target, frame.bytes());
    }
}

/// An inline page frame split around the zero run it elides.
fn inline_page_zero_gap(
    frame: &PersistedPhysicalRecoveryFrame,
) -> Option<super::inline_page_gap::ZeroGap<'_>> {
    matches!(
        frame.subject,
        PersistedPhysicalDataFrameSubject::InlinePage(_)
    )
    .then(|| elide_zero_gap(frame.bytes()))
    .flatten()
}

/// The chunk header of an extent chunk frame whose payload is exactly the
/// slice of its record that `records` holds.
fn record_slice_header<'f>(
    frame: &'f PersistedPhysicalRecoveryFrame,
    roster: &[PersistedRecordIdentity],
    records: RedoMemberRecords<'_>,
) -> Option<&'f [u8]> {
    let PersistedPhysicalDataFrameSubject::ExtentChunk(chunk) = frame.subject else {
        return None;
    };
    let (header, payload) = frame.bytes().split_at_checked(EXTENT_CHUNK_HEADER_BYTES)?;
    (records.chunk_slice(roster, chunk, payload.len())? == payload).then_some(header)
}

pub(super) fn read_frame<S: PhysicalRecoveryDecodeStorage>(
    bytes: &[u8],
    roster: &[PersistedRecordIdentity],
    records: Option<RedoMemberRecords<'_>>,
    remaining_slice_bytes: &mut usize,
    remaining_gap_bytes: &mut usize,
    storage: &mut S,
) -> Result<PersistedPhysicalRecoveryFrame, PhysicalRecoveryDecodeFailure<S::Denial>> {
    let mut cursor = Cursor::new(bytes);
    let (subject, coordinate, bytes) = read_subject_coordinate(&mut cursor)?;
    let written = cursor.field()?;
    let tail = match bytes {
        FrameBytes::ZeroGap => cursor.field()?,
        FrameBytes::Literal | FrameBytes::ChunkRecordSlice => &[],
    };
    cursor.end()?;
    match bytes {
        FrameBytes::Literal => {
            PersistedPhysicalRecoveryFrame::new_with_storage(subject, coordinate, written, storage)
        }
        FrameBytes::ChunkRecordSlice => {
            let payload = restored_payload(subject, coordinate, written, roster, records)?;
            *remaining_slice_bytes = remaining_slice_bytes
                .checked_sub(payload.len())
                .ok_or(PhysicalRecoveryProjectionDenial::InvalidFrame)?;
            PersistedPhysicalRecoveryFrame::joined_with_storage(
                subject,
                coordinate,
                [written, payload],
                0,
                storage,
            )
        }
        FrameBytes::ZeroGap => {
            let gap = restored_gap(coordinate.length() as usize, written.len(), tail.len())
                .ok_or(PhysicalRecoveryProjectionDenial::InvalidFrame)?;
            *remaining_gap_bytes = remaining_gap_bytes
                .checked_sub(gap)
                .ok_or(PhysicalRecoveryProjectionDenial::InvalidFrame)?;
            PersistedPhysicalRecoveryFrame::joined_with_storage(
                subject,
                coordinate,
                [written, tail],
                gap,
                storage,
            )
        }
    }
}

/// The record slice a referenced extent chunk frame carries after `header`.
/// Only an extent chunk inside a member that holds its record may refer.
fn restored_payload<'r>(
    subject: PersistedPhysicalDataFrameSubject,
    coordinate: RecordFrameCoordinate,
    header: &[u8],
    roster: &[PersistedRecordIdentity],
    records: Option<RedoMemberRecords<'r>>,
) -> Result<&'r [u8], PhysicalRecoveryProjectionDenial> {
    let PersistedPhysicalDataFrameSubject::ExtentChunk(chunk) = subject else {
        return Err(PhysicalRecoveryProjectionDenial::InvalidFrame);
    };
    let length = (coordinate.length() as usize)
        .checked_sub(EXTENT_CHUNK_HEADER_BYTES)
        .filter(|_| header.len() == EXTENT_CHUNK_HEADER_BYTES)
        .ok_or(PhysicalRecoveryProjectionDenial::InvalidFrame)?;
    records
        .and_then(|records| records.chunk_slice(roster, chunk, length))
        .ok_or(PhysicalRecoveryProjectionDenial::InvalidFrame)
}
