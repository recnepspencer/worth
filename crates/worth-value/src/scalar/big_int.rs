//! Arbitrary-precision integers in canonical limb form.

use std::cmp::Ordering;
use std::fmt;

use crate::Error;

/// A signed integer of any width: little-endian `u32` limbs with no leading
/// zero limb, and zero is non-negative with no limbs.
#[derive(Clone, Debug, Default, Eq, Hash, PartialEq)]
pub struct BigInt {
    negative: bool,
    limbs: Vec<u32>,
}

impl BigInt {
    pub fn from_i128(value: i128) -> Self {
        let mut magnitude = value.unsigned_abs();
        let mut limbs = Vec::new();
        while magnitude != 0 {
            limbs.push(low_limb(magnitude.to_le_bytes()));
            magnitude >>= 32;
        }
        Self {
            negative: value < 0,
            limbs,
        }
    }

    /// Admits only the canonical form, as a decoder must.
    pub fn from_limbs(negative: bool, limbs: Vec<u32>) -> Result<Self, Error> {
        if limbs.last() == Some(&0) {
            return Err(Error::NonCanonical {
                reason: "big integer has a leading zero limb",
            });
        }
        if negative && limbs.is_empty() {
            return Err(Error::NonCanonical {
                reason: "zero is never negative",
            });
        }
        Ok(Self { negative, limbs })
    }

    pub fn is_negative(&self) -> bool {
        self.negative
    }

    pub fn limbs(&self) -> &[u32] {
        &self.limbs
    }

    pub fn to_i128(&self) -> Option<i128> {
        if self.limbs.len() > 4 {
            return None;
        }
        let magnitude = self
            .limbs
            .iter()
            .rev()
            .fold(0_u128, |acc, &limb| (acc << 32) | u128::from(limb));
        if self.negative {
            0_i128.checked_sub_unsigned(magnitude)
        } else {
            i128::try_from(magnitude).ok()
        }
    }

    fn cmp_magnitude(&self, other: &Self) -> Ordering {
        self.limbs
            .len()
            .cmp(&other.limbs.len())
            .then_with(|| self.limbs.iter().rev().cmp(other.limbs.iter().rev()))
    }
}

impl Ord for BigInt {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.negative, other.negative) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (false, false) => self.cmp_magnitude(other),
            (true, true) => other.cmp_magnitude(self),
        }
    }
}

impl PartialOrd for BigInt {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for BigInt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.limbs.is_empty() {
            return f.write_str("0");
        }
        let mut limbs = self.limbs.clone();
        let mut chunks = Vec::new();
        while !limbs.is_empty() {
            let mut remainder = 0_u64;
            for limb in limbs.iter_mut().rev() {
                let value = (remainder << 32) | u64::from(*limb);
                // `remainder < 10^9`, so the quotient is below 2^32 and
                // its low limb is all of it.
                *limb = low_limb((value / 1_000_000_000).to_le_bytes());
                remainder = value % 1_000_000_000;
            }
            chunks.push(remainder);
            while limbs.last() == Some(&0) {
                limbs.pop();
            }
        }
        if self.negative {
            f.write_str("-")?;
        }
        let mut chunks = chunks.iter().rev();
        if let Some(first) = chunks.next() {
            write!(f, "{first}")?;
        }
        chunks.try_for_each(|chunk| write!(f, "{chunk:09}"))
    }
}

/// The low 32 bits of a little-endian integer, the same bits a truncating
/// cast keeps.
fn low_limb<const N: usize>(le_bytes: [u8; N]) -> u32 {
    let mut limb = [0_u8; 4];
    for (slot, byte) in limb.iter_mut().zip(le_bytes) {
        *slot = byte;
    }
    u32::from_le_bytes(limb)
}
