//! Lossless integer widenings the standard library leaves fallible because a
//! hypothetical target could make them narrowing. WORTH builds only for
//! targets whose `usize` is 32 or 64 bits; the assertions below refuse any
//! other target at compile time, so these conversions never lose a value.

const _: () = assert!(usize::BITS >= u32::BITS && usize::BITS <= u64::BITS);

/// `n` as a `u64`: every supported `usize` fits.
#[inline]
#[must_use]
pub fn usize_to_u64(n: usize) -> u64 {
    // The compile-time assertion makes the fallback unreachable.
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// `n` as a `usize`: every supported `usize` holds a `u32`.
#[inline]
#[must_use]
pub fn u32_to_usize(n: u32) -> usize {
    // The compile-time assertion makes the fallback unreachable.
    usize::try_from(n).unwrap_or(usize::MAX)
}
