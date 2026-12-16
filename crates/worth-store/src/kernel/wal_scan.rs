//! Cutting a WAL segment into frames by their declared lengths.
//!
//! The scan is total: for every byte string it returns the ends of the
//! back-to-back frames whose declared payload fits, and stops at the first
//! header that does not. Each step either consumes one whole frame or stops,
//! so a scan takes at most `frames + 1` steps, and every frame consumes at
//! least a header, so it reports at most `bytes / FRAME_HEADER_BYTES` frames.
//! Checksums are checked over these spans afterwards.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// Bytes in a frame header: payload length, CRC32C, LSN, epoch, kind
    /// and three reserved bytes.
    pub(crate) const FRAME_HEADER_BYTES: usize = 24;
    /// The largest payload one frame carries.
    pub(crate) const MAX_FRAME_PAYLOAD: usize = 16 * 1024 * 1024;

    /// The frames found from `start`.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) struct FrameSpans {
        /// Where each frame ends, ascending.
        pub(crate) ends: Vec<usize>,
        /// The end of the last whole frame, or the start.
        pub(crate) stop: usize,
        /// Loop iterations the scan took.
        pub(crate) steps: usize,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// Where a frame whose header starts at `at` with a `payload`-byte body
    /// ends: the step `frame_end` takes, and the one a chunked record's wire
    /// length is summed from.
    pub(crate) open spec fn spec_frame_end(at: int, payload: int) -> int {
        at + FRAME_HEADER_BYTES as int + payload
    }
}

verus_fn! {
    /// The little-endian `u32` at `at`.
    fn read_u32(bytes: &[u8], at: usize) -> (result: u32);
    requires { at + 4 <= bytes@.len(), bytes@.len() <= usize::MAX, }
    ensures { true, }
    body {
        // `requires` puts all four bytes in bounds, so no `0` fallback is taken.
        u32::from(bytes.get(at).copied().unwrap_or(0))
            | (u32::from(bytes.get(at + 1).copied().unwrap_or(0)) << 8u32)
            | (u32::from(bytes.get(at + 2).copied().unwrap_or(0)) << 16u32)
            | (u32::from(bytes.get(at + 3).copied().unwrap_or(0)) << 24u32)
    }
}

verus_fn! {
    /// The end of the frame whose header starts at `at`, if its declared
    /// payload fits both the input and the frame ceiling.
    pub(crate) fn frame_end(at: usize, total: usize, payload: u32) -> (result: Option<usize>);
    ensures {
        match result {
            Some(end) => at + FRAME_HEADER_BYTES <= end
                && end <= total
                && end == spec_frame_end(at as int, payload as int),
            None => !(at <= total
                && FRAME_HEADER_BYTES <= total - at
                && payload as int <= MAX_FRAME_PAYLOAD
                && payload as int <= total - at - FRAME_HEADER_BYTES),
        },
    }
    body {
        // A `u32` always fits the 64-bit `usize`; the saturated fallback
        // would refuse the frame rather than admit it.
        let payload_bytes = usize::try_from(payload).unwrap_or(usize::MAX);
        if at <= total
            && FRAME_HEADER_BYTES <= total - at
            && payload_bytes <= MAX_FRAME_PAYLOAD
            && payload_bytes <= total - at - FRAME_HEADER_BYTES
        {
            Some(at + FRAME_HEADER_BYTES + payload_bytes)
        } else {
            None
        }
    }
}

verus_loop_fn! {
    /// Every whole frame in `bytes[start..]`, in order.
    pub(crate) fn frame_spans(bytes: &[u8], start: usize) -> (result: FrameSpans);
    requires { start <= bytes@.len(), }
    ensures {
        start <= result.stop <= bytes@.len(),
        result.ends@.len() * FRAME_HEADER_BYTES <= result.stop - start,
        result.steps <= result.ends@.len() + 1,
        forall|i: int| 0 <= i < result.ends@.len() ==> start < #[trigger] result.ends@[i] <= result.stop,
        forall|i: int, j: int| 0 <= i < j < result.ends@.len()
            ==> #[trigger] result.ends@[i] < #[trigger] result.ends@[j],
        result.ends@.len() > 0 ==> result.ends@[result.ends@.len() - 1] == result.stop,
    }
    init {
        let mut ends: Vec<usize> = Vec::new();
        let mut at: usize = start;
        let mut open: bool = true;
        let mut steps: usize = 0;
    }
    while (open && at < bytes.len())
    invariant {
        start <= at <= bytes@.len(),
        ends@.len() * FRAME_HEADER_BYTES <= at - start,
        steps == ends@.len() + if open { 0int } else { 1int },
        forall|i: int| 0 <= i < ends@.len() ==> start < #[trigger] ends@[i] <= at,
        forall|i: int, j: int| 0 <= i < j < ends@.len() ==> #[trigger] ends@[i] < #[trigger] ends@[j],
        ends@.len() > 0 ==> ends@[ends@.len() - 1] == at,
    }
    decreases { bytes@.len() - at, if open { 1int } else { 0int }, }
    step {
        if bytes.len() - at < FRAME_HEADER_BYTES {
            open = false;
        } else {
            let payload = read_u32(bytes, at);
            match frame_end(at, bytes.len(), payload) {
                Some(end) => {
                    ends.push(end);
                    at = end;
                }
                None => {
                    open = false;
                }
            }
        }
        steps += 1;
    }
    after {
        FrameSpans { ends, stop: at, steps }
    }
}
