//! The frame every blob artifact is a sequence of: a little-endian `u32`
//! body length, the body (a kind byte and its fields), and a CRC32C of the
//! length and body.

use worth_id::{u32_to_usize, usize_to_u64};

use crate::little_endian::LeWriter;
use crate::{Error, Media};

/// The length prefix and the CRC32C around every frame body.
pub(super) const FRAME_OVERHEAD: u64 = 8;

/// One frame around `kind` and the concatenation of `parts`; a body a
/// `u32` cannot measure is [`Error::TooLarge`].
pub(crate) fn encode(kind: u8, parts: &[&[u8]]) -> Result<Vec<u8>, Error> {
    let body = 1 + parts.iter().map(|part| part.len()).sum::<usize>();
    let declared = u32::try_from(body).map_err(|_| Error::TooLarge {
        bytes: usize_to_u64(body),
        limit: u64::from(u32::MAX),
    })?;
    let mut writer = LeWriter::with_capacity(body + 8);
    writer.u32(declared).u8(kind);
    for part in parts {
        writer.bytes(part);
    }
    Ok(writer.finish_with_crc())
}

/// The kind and body of `bytes` when they are exactly one whole frame
/// whose CRC32C matches.
pub(crate) fn decode(bytes: &[u8]) -> Option<(u8, &[u8])> {
    let (prefix, rest) = bytes.split_first_chunk::<4>()?;
    let declared = u32_to_usize(u32::from_le_bytes(*prefix));
    let (covered, crc) = bytes.split_last_chunk::<4>()?;
    if declared == 0 || rest.len() != declared + 4 {
        return None;
    }
    if crate::crc32c::checksum(&[covered]) != u32::from_le_bytes(*crc) {
        return None;
    }
    let (kind, body) = rest.get(..declared)?.split_first()?;
    Some((*kind, body))
}

/// What lies at one offset of an artifact being scanned.
pub(crate) enum Scanned {
    /// A whole frame whose CRC32C matches, ending at `end`.
    Whole { kind: u8, body: Vec<u8>, end: u64 },
    /// A frame whose declared length fits the artifact but whose bytes
    /// fail their CRC32C: bit rot, or the torn last frame of a crash.
    Damaged { end: u64 },
    /// No whole frame: the artifact ends inside the length prefix, or the
    /// declared length runs past its end.
    Short,
}

/// Reads the frame at `at` of `name`, whose length is `len`.
pub(crate) fn scan_at(media: &dyn Media, name: &str, at: u64, len: u64) -> Result<Scanned, Error> {
    if at + 4 > len {
        return Ok(Scanned::Short);
    }
    let prefix = media.read_range(name, at, 4)?;
    let Some(declared) = prefix
        .first_chunk::<4>()
        .map(|len| u32::from_le_bytes(*len))
    else {
        return Ok(Scanned::Short);
    };
    let end = at + FRAME_OVERHEAD + u64::from(declared);
    if declared == 0 || end > len {
        return Ok(Scanned::Short);
    }
    let mut whole = prefix;
    whole.extend(media.read_range(name, at + 4, u32_to_usize(declared) + 4)?);
    Ok(match decode(&whole) {
        Some((kind, body)) => Scanned::Whole {
            kind,
            body: body.to_vec(),
            end,
        },
        None => Scanned::Damaged { end },
    })
}
