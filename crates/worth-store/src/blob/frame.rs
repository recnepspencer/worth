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

/// Maximum bytes read in one sequential window during segment tail scanning.
const SCAN_WINDOW_BYTES: usize = 1 << 20;

/// Reads the frame at `at` of `name`, whose length is `len`.
pub(crate) fn scan_at(
    media: &dyn Media,
    name: &str,
    at: u64,
    len: u64,
    magic: &[u8; 8],
) -> Result<Scanned, Error> {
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
    scanned(name, &whole, at, end, magic)
}

fn scanned(name: &str, whole: &[u8], at: u64, end: u64, magic: &[u8; 8]) -> Result<Scanned, Error> {
    // A complete first frame carries its magic after the length and kind.
    // Preserve ordinary torn-frame recovery for damage to this format.
    if at == 0
        && let Some((prefix @ [_, _, _, _, 1], bytes)) = whole.split_first_chunk::<5>()
    {
        crate::little_endian::check_version(name, bytes, magic, [prefix, &[]])?;
    }
    Ok(match decode(whole) {
        Some((kind, body)) => Scanned::Whole {
            kind,
            body: body.to_vec(),
            end,
        },
        None => Scanned::Damaged { end },
    })
}

/// Buffered sequential frame scanner over `0..len` of one artifact.
/// Never reads past `len` and produces bit-exact `Scanned` results as `scan_at`.
pub(crate) struct FrameScanner<'a> {
    media: &'a dyn Media,
    name: &'a str,
    len: u64,
    buf_start: u64,
    buf: Vec<u8>,
}

impl<'a> FrameScanner<'a> {
    pub(crate) fn new(media: &'a dyn Media, name: &'a str, len: u64) -> Self {
        Self {
            media,
            name,
            len,
            buf_start: 0,
            buf: Vec::new(),
        }
    }

    fn ensure(&mut self, at: u64, need: usize) -> Result<bool, Error> {
        let end = at.saturating_add(usize_to_u64(need));
        if end > self.len {
            return Ok(false);
        }
        let buf_end = self.buf_start.saturating_add(usize_to_u64(self.buf.len()));
        if at >= self.buf_start && end <= buf_end {
            return Ok(true);
        }
        let avail = self.len.saturating_sub(at);
        let want = usize_to_u64(need.max(SCAN_WINDOW_BYTES)).min(avail);
        let read_len = usize::try_from(want).map_err(|_| Error::Exhausted)?;
        self.buf = self.media.read_range(self.name, at, read_len)?;
        self.buf_start = at;
        Ok(self.buf.len() >= need)
    }

    pub(crate) fn next_at(&mut self, at: u64, magic: &[u8; 8]) -> Result<Scanned, Error> {
        if at + 4 > self.len || !self.ensure(at, 4)? {
            return Ok(Scanned::Short);
        }
        let rel = usize::try_from(at - self.buf_start).map_err(|_| Error::Exhausted)?;
        let Some(declared) = self
            .buf
            .get(rel..rel + 4)
            .and_then(|s| s.first_chunk::<4>())
            .map(|bytes| u32::from_le_bytes(*bytes))
        else {
            return Ok(Scanned::Short);
        };
        let end = at + FRAME_OVERHEAD + u64::from(declared);
        if declared == 0 || end > self.len {
            return Ok(Scanned::Short);
        }
        let total = usize::try_from(end - at).map_err(|_| Error::Exhausted)?;
        if !self.ensure(at, total)? {
            return Ok(Scanned::Short);
        }
        let rel = usize::try_from(at - self.buf_start).map_err(|_| Error::Exhausted)?;
        let Some(whole) = self.buf.get(rel..rel + total) else {
            return Ok(Scanned::Short);
        };
        scanned(self.name, whole, at, end, magic)
    }
}
