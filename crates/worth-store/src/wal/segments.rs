//! Segment names and the retained segment chain.

use worth_id::HomeId;

use crate::kernel::{retirable_segments, segments_ascend};
use crate::media::sync_full;
use crate::wal::frame::encode_segment_header;
use crate::{Error, Media};

pub(crate) const WAL_DIR: &str = "wal";

/// One retained segment: its file index and the LSN of its first frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Segment {
    pub(crate) index: u64,
    pub(crate) first_lsn: u64,
}

impl Segment {
    pub(crate) fn name(self) -> SegmentName {
        segment_name(self.index)
    }
}

/// `wal/<16 lowercase hex digits>.wal`, formatted on the stack: a commit
/// names its segment on every append and sync without allocating.
pub(crate) struct SegmentName([u8; 24]);

impl std::ops::Deref for SegmentName {
    type Target = str;

    fn deref(&self) -> &str {
        // `segment_name` writes only ASCII, so the empty fallback is never taken.
        std::str::from_utf8(&self.0).unwrap_or_default()
    }
}

pub(crate) fn segment_name(index: u64) -> SegmentName {
    let mut name = *b"wal/0000000000000000.wal";
    let nibbles = index
        .to_be_bytes()
        .into_iter()
        .flat_map(|byte| [byte >> 4, byte & 0xf]);
    for (digit, nibble) in name.iter_mut().skip(4).zip(nibbles) {
        *digit = lowercase_hex_digit(nibble);
    }
    SegmentName(name)
}

/// The lowercase hexadecimal digit of a nibble (`0..16`).
fn lowercase_hex_digit(nibble: u8) -> u8 {
    if nibble < 10 {
        b'0' + nibble
    } else {
        b'a' + (nibble - 10)
    }
}

/// The index a segment file name (within the WAL directory) encodes.
pub(crate) fn parse_segment(file: &str) -> Option<u64> {
    let hex = file.strip_suffix(".wal")?;
    if hex.len() != 16
        || !hex
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return None;
    }
    u64::from_str_radix(hex, 16).ok()
}

/// Whether the chain's first LSNs ascend strictly (the verified check).
pub(crate) fn chain_ascends(chain: &[Segment]) -> bool {
    let firsts: Vec<u64> = chain.iter().map(|segment| segment.first_lsn).collect();
    segments_ascend(&firsts)
}

/// How many leading sealed segments hold only LSNs at or below `cutoff`;
/// the active segment is never counted.
pub(crate) fn retirable(sealed: &[Segment], active: Segment, cutoff: u64) -> usize {
    let firsts: Vec<u64> = sealed
        .iter()
        .chain(std::iter::once(&active))
        .map(|segment| segment.first_lsn)
        .collect();
    retirable_segments(&firsts, cutoff)
}

/// Writes a segment header, syncs it, and publishes the name.
pub(crate) fn create_segment(
    media: &dyn Media,
    home: HomeId,
    segment: Segment,
) -> Result<(), Error> {
    let name = segment.name();
    media.append(&name, &encode_segment_header(home, segment.first_lsn))?;
    sync_full(media, &name)?;
    media.sync_namespace(WAL_DIR)
}
