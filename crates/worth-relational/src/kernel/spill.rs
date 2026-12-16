//! Where a field's bytes are stored: in its row, or out of line in the blob
//! store with a reference left in the row.
//!
//! The threshold is a protocol constant, so every writer and every replay
//! classifies one value one way: a `Bytes` or `Text` field shorter than the
//! threshold is inline, one at or past it is spilled, and no other kind
//! spills. A stored slot is admitted only in the form its length classifies
//! to, so a value has exactly one stored image. Both bodies are one
//! comparison chain with no loop.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// A `Bytes` or `Text` field of at least this many bytes is spilled.
    pub(crate) const SPILL_THRESHOLD_BYTES: usize = 16 * 1024;
    /// The longest field any decoder admits: `DecodeBudget::STORED`'s bytes.
    pub(crate) const MAX_STORED_BYTES: usize = 0xFFFF_FFFF - 5;

    /// Where one field of `byte_len` bytes is stored.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum SpillDisposition {
        Inline,
        Spill,
        RejectTooLarge,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub(crate) open spec fn spec_spills(kind_is_spillable: bool, byte_len: usize) -> bool {
        kind_is_spillable && SPILL_THRESHOLD_BYTES <= byte_len <= MAX_STORED_BYTES
    }

    pub(crate) open spec fn spec_inline(kind_is_spillable: bool, byte_len: usize) -> bool {
        !kind_is_spillable || byte_len < SPILL_THRESHOLD_BYTES
    }
}

verus_fn! {
    /// Classifies a field as it enters: every length has exactly one answer.
    pub(crate) fn classify_spill(kind_is_spillable: bool, byte_len: usize) -> (verdict: SpillDisposition);
    ensures {
        verdict == SpillDisposition::Inline <==> spec_inline(kind_is_spillable, byte_len),
        verdict == SpillDisposition::Spill <==> spec_spills(kind_is_spillable, byte_len),
        verdict == SpillDisposition::RejectTooLarge <==> (kind_is_spillable && byte_len > MAX_STORED_BYTES),
    }
    body {
        if !kind_is_spillable || byte_len < SPILL_THRESHOLD_BYTES {
            SpillDisposition::Inline
        } else if byte_len <= MAX_STORED_BYTES {
            SpillDisposition::Spill
        } else {
            SpillDisposition::RejectTooLarge
        }
    }
}

verus_fn! {
    /// Whether a stored slot is the one image its value has: an inline slot
    /// only where the value classifies inline, a spilled slot only where it
    /// classifies spilled and its reference names the bytes by one digest.
    pub(crate) fn admit_stored_slot(is_spilled: bool, kind_is_spillable: bool, byte_len: usize, digests_match: bool) -> (admitted: bool);
    ensures {
        admitted <==> if is_spilled {
            spec_spills(kind_is_spillable, byte_len) && digests_match
        } else {
            spec_inline(kind_is_spillable, byte_len)
        },
        admitted && is_spilled ==> byte_len >= SPILL_THRESHOLD_BYTES,
        admitted && !is_spilled && kind_is_spillable ==> byte_len < SPILL_THRESHOLD_BYTES,
    }
    body {
        match classify_spill(kind_is_spillable, byte_len) {
            SpillDisposition::Inline => !is_spilled,
            SpillDisposition::Spill => is_spilled && digests_match,
            SpillDisposition::RejectTooLarge => false,
        }
    }
}
