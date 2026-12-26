//! Canonical floating-point values.

use std::cmp::Ordering;

/// An `f32` whose NaN payloads are normalized, so equal values have equal bits.
/// It orders by IEEE-754 `totalOrder`: `-0.0` just below `0.0`, and the one
/// NaN above infinity.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct CanonicalF32(u32);

impl CanonicalF32 {
    pub fn from_f32(value: f32) -> Self {
        Self::from_bits(value.to_bits())
    }

    pub fn from_bits(bits: u32) -> Self {
        if f32::from_bits(bits).is_nan() {
            Self(f32::NAN.to_bits())
        } else {
            Self(bits)
        }
    }

    pub const fn bits(self) -> u32 {
        self.0
    }

    pub fn to_f32(self) -> f32 {
        f32::from_bits(self.0)
    }

    pub(crate) fn is_canonical_bits(bits: u32) -> bool {
        !f32::from_bits(bits).is_nan() || bits == f32::NAN.to_bits()
    }
}

/// A finite stored number with one representation of zero.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct CanonicalF64(u64);

impl CanonicalF64 {
    pub const ZERO: Self = Self(0);

    /// Unsigned key preserving the total order of IEEE-754 binary64 bits.
    pub const fn sort_rank_bits(bits: u64) -> u64 {
        if bits >> 63 == 0 {
            bits ^ (1 << 63)
        } else {
            !bits
        }
    }

    /// Unsigned key preserving the total order of canonical finite floats.
    pub const fn sort_rank(self) -> u64 {
        Self::sort_rank_bits(self.0)
    }

    pub fn from_f64(value: f64) -> Result<Self, crate::Error> {
        if !value.is_finite() {
            return Err(crate::Error::OutOfRange {
                what: "finite binary64 number",
            });
        }
        Ok(if value == 0.0 {
            Self::ZERO
        } else {
            Self(value.to_bits())
        })
    }

    pub fn from_bits(bits: u64) -> Result<Self, crate::Error> {
        Self::from_f64(f64::from_bits(bits))
    }

    pub const fn bits(self) -> u64 {
        self.0
    }

    pub fn to_f64(self) -> f64 {
        f64::from_bits(self.0)
    }
}

impl Ord for CanonicalF32 {
    fn cmp(&self, other: &Self) -> Ordering {
        self.to_f32().total_cmp(&other.to_f32())
    }
}

impl PartialOrd for CanonicalF32 {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for CanonicalF64 {
    fn cmp(&self, other: &Self) -> Ordering {
        self.to_f64().total_cmp(&other.to_f64())
    }
}

impl PartialOrd for CanonicalF64 {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
