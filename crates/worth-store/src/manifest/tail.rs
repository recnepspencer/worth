//! Pre-allocated 2-slot ping-pong durable watermark (`durable_tail`).
//!
//! Each strict receipt advances the durable floor by overwriting the older
//! of two fixed 64-byte checksummed slots in place and syncing the file:
//! zero temp files, zero renames, zero directory syncs, zero heap
//! allocations in steady state. After a crash mid-write of one slot, its
//! CRC fails and recovery or a concurrent read-only snapshot cleanly falls
//! back to the intact prior slot (or the manifest's own `durable_through`).

use worth_id::{usize_to_u64, HomeId};

use crate::crc32c::crc32c;
use crate::media::sync_full;
use crate::{Error, Media};

pub(crate) const TAIL_NAME: &str = "durable_tail";
pub(crate) const TAIL_SLOT_BYTES: usize = 64;
const TAIL_FILE_BYTES: usize = TAIL_SLOT_BYTES * 2;
const TAIL_MAGIC: [u8; 8] = *b"WRSTAIL1";

/// One valid watermark recovered from `durable_tail`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct TailWatermark {
    pub(crate) seq: u64,
    pub(crate) durable_through: u64,
}

/// Tracks the alternating ping-pong slot state for one open store.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TailWriter {
    seq: u64,
    initialized: bool,
}

impl TailWriter {
    pub(crate) const fn new(seq: u64, initialized: bool) -> Self {
        Self { seq, initialized }
    }

    /// A new recovery epoch invalidates slots from earlier epochs without
    /// needing to re-create or re-sync an already pre-allocated file name.
    pub(crate) fn reset_for_epoch(&mut self) {
        self.seq = 0;
    }

    /// Durably writes `durable_through` into the next alternating slot.
    pub(crate) fn write_next(
        &mut self,
        media: &dyn Media,
        home: HomeId,
        epoch: u32,
        durable_through: u64,
    ) -> Result<(), Error> {
        let next_seq = self.seq.checked_add(1).ok_or(Error::Exhausted)?;
        let slot = encode_slot(home, epoch, next_seq, durable_through);
        if !self.initialized {
            let mut both = [0u8; TAIL_FILE_BYTES];
            if let Some(first) = both.get_mut(..TAIL_SLOT_BYTES) {
                first.copy_from_slice(&slot);
            }
            media.write_at(TAIL_NAME, 0, &both)?;
            sync_full(media, TAIL_NAME)?;
            media.sync_namespace("")?;
            self.initialized = true;
        } else {
            let offset = slot_offset(next_seq);
            media.write_at(TAIL_NAME, offset, &slot)?;
            sync_full(media, TAIL_NAME)?;
        }
        self.seq = next_seq;
        Ok(())
    }
}

/// Alternating byte offset for `seq`: 1 -> 0, 2 -> 64, 3 -> 0, ...
pub(crate) fn slot_offset(seq: u64) -> u64 {
    ((seq.wrapping_sub(1)) & 1) * usize_to_u64(TAIL_SLOT_BYTES)
}

pub(crate) fn encode_slot(
    home: HomeId,
    epoch: u32,
    seq: u64,
    durable_through: u64,
) -> [u8; TAIL_SLOT_BYTES] {
    let mut buf = [0u8; TAIL_SLOT_BYTES];
    if let Some(dst) = buf.get_mut(0..8) {
        dst.copy_from_slice(&TAIL_MAGIC);
    }
    if let Some(dst) = buf.get_mut(8..24) {
        dst.copy_from_slice(&home.to_bytes());
    }
    if let Some(dst) = buf.get_mut(24..28) {
        dst.copy_from_slice(&epoch.to_le_bytes());
    }
    if let Some(dst) = buf.get_mut(32..40) {
        dst.copy_from_slice(&seq.to_le_bytes());
    }
    if let Some(dst) = buf.get_mut(40..48) {
        dst.copy_from_slice(&durable_through.to_le_bytes());
    }
    let crc = buf.get(..60).map_or(0, crc32c);
    if let Some(dst) = buf.get_mut(60..64) {
        dst.copy_from_slice(&crc.to_le_bytes());
    }
    buf
}

fn decode_slot(slot: &[u8], expected_home: HomeId, expected_epoch: u32) -> Option<TailWatermark> {
    if slot.len() != TAIL_SLOT_BYTES {
        return None;
    }
    if slot.get(0..8)? != TAIL_MAGIC {
        return None;
    }
    let body = slot.get(..60)?;
    let stored_crc = u32::from_le_bytes(slot.get(60..64)?.try_into().ok()?);
    if crc32c(body) != stored_crc {
        return None;
    }
    let home = HomeId::from_bytes(slot.get(8..24)?.try_into().ok()?);
    let epoch = u32::from_le_bytes(slot.get(24..28)?.try_into().ok()?);
    let reserved = u32::from_le_bytes(slot.get(28..32)?.try_into().ok()?);
    let seq = u64::from_le_bytes(slot.get(32..40)?.try_into().ok()?);
    let durable_through = u64::from_le_bytes(slot.get(40..48)?.try_into().ok()?);
    if home != expected_home || epoch != expected_epoch || reserved != 0 || seq == 0 {
        return None;
    }
    Some(TailWatermark {
        seq,
        durable_through,
    })
}

/// Decodes both ping-pong slots and returns the valid slot with the highest
/// `seq` matching `(home, epoch)`. A torn or prior-epoch slot is ignored.
pub(crate) fn decode_tail(bytes: &[u8], home: HomeId, epoch: u32) -> Option<TailWatermark> {
    let first = bytes
        .get(0..TAIL_SLOT_BYTES)
        .and_then(|s| decode_slot(s, home, epoch));
    let second = bytes
        .get(TAIL_SLOT_BYTES..TAIL_FILE_BYTES)
        .and_then(|s| decode_slot(s, home, epoch));
    match (first, second) {
        (Some(a), Some(b)) => Some(if b.seq > a.seq { b } else { a }),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

/// Reads `durable_tail` if present, returning `(best_watermark, preallocated)`.
pub(crate) fn read_tail(
    media: &dyn Media,
    home: HomeId,
    epoch: u32,
) -> Result<(Option<TailWatermark>, bool), Error> {
    let Some(len) = media.stat(TAIL_NAME)? else {
        return Ok((None, false));
    };
    let read_len = usize::try_from(len)
        .unwrap_or(TAIL_FILE_BYTES)
        .min(TAIL_FILE_BYTES);
    if read_len == 0 {
        return Ok((None, false));
    }
    let bytes = media.read_range(TAIL_NAME, 0, read_len)?;
    let preallocated = len >= usize_to_u64(TAIL_FILE_BYTES);
    Ok((decode_tail(&bytes, home, epoch), preallocated))
}
