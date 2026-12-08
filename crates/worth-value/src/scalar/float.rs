//! Floats with exactly one NaN.

/// An `f32` whose NaN payloads are normalized, so equal values have equal bits.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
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

/// An `f64` whose NaN payloads are normalized, so equal values have equal bits.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct CanonicalF64(u64);

impl CanonicalF64 {
    pub fn from_f64(value: f64) -> Self {
        Self::from_bits(value.to_bits())
    }

    pub fn from_bits(bits: u64) -> Self {
        if f64::from_bits(bits).is_nan() {
            Self(f64::NAN.to_bits())
        } else {
            Self(bits)
        }
    }

    pub const fn bits(self) -> u64 {
        self.0
    }

    pub fn to_f64(self) -> f64 {
        f64::from_bits(self.0)
    }

    pub(crate) fn is_canonical_bits(bits: u64) -> bool {
        !f64::from_bits(bits).is_nan() || bits == f64::NAN.to_bits()
    }
}
