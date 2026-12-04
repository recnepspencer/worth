//! An inline page frame written without its free gap.
//!
//! An inline page keeps its slot directory at the front and its record bytes
//! at the back, and every byte between them is zero (`inspect_inline_page`
//! refuses a page whose gap is not). A literal frame logs that gap byte for
//! byte on every append to the page. The frame's longest zero run is instead
//! written as the bytes before and after it, and decoding restores the
//! identical frame at its coordinate's length. The encoder elides only bytes
//! it has checked are zero; the member decoder still checks every restored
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
/// enough to elide and the frame is short enough to restore.
pub(super) fn elide_zero_gap(frame: &[u8]) -> Option<ZeroGap<'_>> {
    if frame.len() > MAXIMUM_GAPPED_FRAME_BYTES {
        return None;
    }
    let (start, length) = longest_zero_run(frame);
    let end = start.checked_add(length)?;
    let elided = frame.get(start..end)?;
    (length >= MINIMUM_ELIDED_ZERO_BYTES && elided.iter().all(|byte| *byte == 0)).then(|| ZeroGap {
        head: &frame[..start],
        tail: &frame[end..],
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

/// The start and length of the leftmost longest run of zero bytes, a word at
/// a time where the frame is zero (an inline page is mostly gap).
fn longest_zero_run(frame: &[u8]) -> (usize, usize) {
    let mut run = ZeroRun::default();
    let words = frame.chunks_exact(8);
    let rest = words.remainder();
    let mut index = 0;
    for word in words {
        if word == [0; 8] {
            run.extend_through(index + 8);
        } else {
            word.iter()
                .enumerate()
                .for_each(|(at, byte)| run.byte(index + at, *byte));
        }
        index += 8;
    }
    rest.iter()
        .enumerate()
        .for_each(|(at, byte)| run.byte(index + at, *byte));
    (run.best_start, run.best_length)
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

    /// The current run reaches `end` (exclusive); a strictly longer run
    /// replaces the best, so ties keep the leftmost.
    fn extend_through(&mut self, end: usize) {
        if end - self.run_start > self.best_length {
            self.best_start = self.run_start;
            self.best_length = end - self.run_start;
        }
    }
}
