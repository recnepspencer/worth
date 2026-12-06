//! An inline page frame written without its free gap.
//!
//! An inline page keeps its slot directory at the front and its record bytes
//! at the back, and every byte between them is zero (`inspect_inline_page`
//! refuses a page whose gap is not). A literal frame logs that gap byte for
//! byte on every append to the page. The frame's longest zero run is instead
//! written as the bytes before and after it, and decoding restores the
//! identical frame at its coordinate's length. The encoder elides only bytes
//! its one scan read as zero; the member decoder still checks every restored
//! frame against its redo target's SHA-256 resulting digest.
use crate::PhysicalPageSizeClass;

/// The shortest zero run a frame elides: the gapped form writes one length
/// prefix (8 bytes) more than a literal frame, so it saves at least 8 bytes.
pub(super) const MINIMUM_ELIDED_ZERO_BYTES: usize = 16;

/// The largest frame a gap restores: one inline page of the largest size
/// class. A gapped frame claiming more is refused before any allocation.
pub(super) const MAXIMUM_GAPPED_FRAME_BYTES: usize = PhysicalPageSizeClass::KiB64.bytes() as usize;

/// Base full-page slack in [`gap_budget`] so a small commit touching up to two
/// newly allocated 64 KiB inline pages (or eight 16 KiB pages) always fits
/// while multi-frame zero-gap amplification stays `O(encoded_bytes)`.
pub(super) const MAXIMUM_BASE_GAPPED_PAGES: usize = 2;

/// Upper bound on cumulative zero-gap bytes restored across all `ZeroGap`
/// frames in one recovery projection of `encoded_bytes`.
pub(super) fn gap_budget(encoded_bytes: usize) -> usize {
    encoded_bytes.saturating_add(MAXIMUM_GAPPED_FRAME_BYTES * MAXIMUM_BASE_GAPPED_PAGES)
}

/// A frame's bytes before and after its elided zero run.
pub(super) struct ZeroGap<'f> {
    pub(super) head: &'f [u8],
    pub(super) tail: &'f [u8],
}

/// `frame` split around its leftmost longest zero run, when that run is long
/// enough to elide and the frame is short enough to restore. The scan reports
/// only bytes it read as zero, so the run is not read again
/// (`specs/lean/inline_page_zero_gap`, `scan_run_zero`).
pub(super) fn elide_zero_gap(frame: &[u8]) -> Option<ZeroGap<'_>> {
    if frame.len() > MAXIMUM_GAPPED_FRAME_BYTES {
        return None;
    }
    let (start, length) = longest_zero_run(frame);
    let end = start.checked_add(length)?;
    debug_assert!(frame[start..end].iter().all(|byte| *byte == 0));
    (length >= MINIMUM_ELIDED_ZERO_BYTES).then_some(ZeroGap {
        head: frame.get(..start)?,
        tail: frame.get(end..)?,
    })
}

/// The zero bytes a gapped frame of `length` restores between a `head` and a
/// `tail` of the given sizes, or `None` when no elided gap could produce them.
pub(super) fn restored_gap(length: usize, head: usize, tail: usize) -> Option<usize> {
    if length > MAXIMUM_GAPPED_FRAME_BYTES {
        return None;
    }
    length
        .checked_sub(head.checked_add(tail)?)
        .filter(|gap| *gap >= MINIMUM_ELIDED_ZERO_BYTES)
}

/// Bytes one all-zero test classifies: a zero block extends the run at once.
const ZERO_SCAN_BLOCK_BYTES: usize = 32;
const ZERO_SCAN_WORD_BYTES: usize = 8;

/// The start and length of the leftmost longest run of zero bytes, a block
/// at a time where the frame is zero (an inline page is mostly gap) and a
/// word at a time where it holds no zero byte (its records). Each step leaves
/// `ZeroRun` exactly as the byte-at-a-time scan does (`scanFrom_zeros`,
/// `scanFrom_nonzero`). O(frame) time, O(1) space.
fn longest_zero_run(frame: &[u8]) -> (usize, usize) {
    let mut run = ZeroRun::default();
    let (blocks, rest) = frame.as_chunks::<ZERO_SCAN_BLOCK_BYTES>();
    let mut index = 0;
    for block in blocks {
        if block.iter().fold(0, |any, byte| any | byte) == 0 {
            run.extend_through(index + ZERO_SCAN_BLOCK_BYTES);
        } else {
            let (words, _) = block.as_chunks::<ZERO_SCAN_WORD_BYTES>();
            for (at, word) in words.iter().enumerate() {
                run.word(index + at * ZERO_SCAN_WORD_BYTES, word);
            }
        }
        index += ZERO_SCAN_BLOCK_BYTES;
    }
    rest.iter()
        .enumerate()
        .for_each(|(at, byte)| run.byte(index + at, *byte));
    (run.best_start, run.best_length)
}

/// Whether some byte of `word` is zero: the borrow of `byte - 1` reaches the
/// high bit only through a zero byte.
const fn has_zero_byte(word: u64) -> bool {
    word.wrapping_sub(0x0101_0101_0101_0101) & !word & 0x8080_8080_8080_8080 != 0
}

#[derive(Default)]
struct ZeroRun {
    best_start: usize,
    best_length: usize,
    run_start: usize,
}

impl ZeroRun {
    fn byte(&mut self, index: usize, byte: u8) {
        if byte == 0 {
            self.extend_through(index + 1);
        } else {
            self.run_start = index + 1;
        }
    }

    /// The eight bytes from `index`: all zero extend the run, none zero
    /// restart it after the word, and a mixed word goes byte by byte.
    fn word(&mut self, index: usize, word: &[u8; ZERO_SCAN_WORD_BYTES]) {
        let value = u64::from_le_bytes(*word);
        if value == 0 {
            self.extend_through(index + ZERO_SCAN_WORD_BYTES);
        } else if !has_zero_byte(value) {
            self.run_start = index + ZERO_SCAN_WORD_BYTES;
        } else {
            word.iter()
                .enumerate()
                .for_each(|(at, byte)| self.byte(index + at, *byte));
        }
    }

    /// The current run reaches `end` (exclusive); a strictly longer run
    /// replaces the best, so ties keep the leftmost.
    fn extend_through(&mut self, end: usize) {
        if end - self.run_start > self.best_length {
            self.best_start = self.run_start;
            self.best_length = end - self.run_start;
        }
    }
}

#[cfg(test)]
mod zero_run_scan_tests;
