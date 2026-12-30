//! Statically dispatched, ordered reduction laws.

mod exact_sum;
mod fold;
mod reduced;

use std::marker::PhantomData;

use crate::{ColumnReader, ColumnWriter, Error, TypeFingerprint, WorthBinaryValue};
pub use fold::{FoldDisclosure, FoldLaw, FoldMode, FoldTypes};
pub use reduced::Reduced;

/// An ordered monoid. Combining adjacent runs must be total and associative,
/// with `empty()` a two-sided identity. Commutativity is not required.
// v2-guard: law-trait
pub trait WorthSummary: WorthBinaryValue + Clone + Eq + Send + Sync + 'static {
    /// Upper bound on the encoded payload, excluding the column type tag.
    const MAX_WIRE_BYTES: usize;
    fn empty() -> Self;
    /// All members of `self` precede those of `later`.
    fn combine(&self, later: &Self) -> Self;
    /// Three to sixteen witnesses including extremes and ties.
    fn samples() -> Vec<Self>;
    /// Cross-check redundant counts in a persisted subtree.
    fn valid_length(&self, _members: u64) -> bool {
        true
    }
}

/// The largest permitted summary payload, in bytes.
pub const MAX_SUMMARY_BYTES: usize = 1024;

/// Checked at monomorphization when the tree installs its summary.
pub const fn summary_wire_bound<S: WorthSummary>() -> usize {
    assert!(
        S::MAX_WIRE_BYTES <= MAX_SUMMARY_BYTES,
        "summary exceeds 1024 bytes"
    );
    S::MAX_WIRE_BYTES
}

/// A signed sum of at most u64::MAX i64 leaves. The unit is a static
/// marker whose codec fingerprint distinguishes stored units. No unit
/// value is constructed. Even u64::MAX copies of either endpoint fit the accumulator.
pub struct ExactSum<Unit>(exact_sum::Total, PhantomData<fn() -> Unit>);

impl<Unit> Copy for ExactSum<Unit> {}
impl<Unit> Clone for ExactSum<Unit> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<Unit> PartialEq for ExactSum<Unit> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
impl<Unit> Eq for ExactSum<Unit> {}
impl<Unit> std::fmt::Debug for ExactSum<Unit> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("ExactSum").field(&self.0).finish()
    }
}

impl<Unit> ExactSum<Unit> {
    pub fn of(amount: i64) -> Self {
        Self(exact_sum::leaf(amount), PhantomData)
    }

    /// Member count and exact total, or None on member-count overflow.
    pub const fn total(self) -> Option<(u64, i128)> {
        self.0
    }
}

impl<Unit: WorthBinaryValue> WorthBinaryValue for ExactSum<Unit> {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.exact_sum", 1)
        .__derived_field("unit", Unit::FINGERPRINT)
        .__derived_field("total", exact_sum::Total::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = exact_sum::Total::MIN_WIRE_BYTES;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.0)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let total = input.read::<exact_sum::Total>()?;
        if total.is_some_and(|(n, s)| !exact_sum::admitted(n, s)) {
            return Err(Error::NonCanonical {
                reason: "sum outside its member count's signed bounds",
            });
        }
        Ok(Self(total, PhantomData))
    }
}

impl<Unit: WorthBinaryValue + 'static> WorthSummary for ExactSum<Unit> {
    const MAX_WIRE_BYTES: usize = 1 + 8 + 16;
    fn valid_length(&self, members: u64) -> bool {
        self.total().is_some_and(|(n, _)| n == members)
    }

    fn empty() -> Self {
        Self(exact_sum::empty(), PhantomData)
    }

    fn combine(&self, later: &Self) -> Self {
        Self(exact_sum::combine(self.0, later.0), PhantomData)
    }

    fn samples() -> Vec<Self> {
        vec![
            Self::empty(),
            Self::of(i64::MIN),
            Self::of(-1),
            Self::of(0),
            Self::of(1),
            Self::of(i64::MAX),
            Self(Some((u64::MAX, 0)), PhantomData),
            Self(None, PhantomData),
        ]
    }
}
