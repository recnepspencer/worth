//! Exact decimals: a coefficient and a power-of-ten scale.

use std::cmp::Ordering;
use std::fmt;
use std::str::FromStr;

use crate::Error;

/// An exact decimal `coefficient × 10^-scale` with at most 38 significant
/// digits and scale `0..=18`.
///
/// The representation is normalized (no trailing zero digits after the
/// point, and zero has scale 0), so equal numbers have equal representations
/// and equal canonical bytes. Ordering is numeric.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct Decimal {
    coefficient: i128,
    scale: u8,
}

const MAX_COEFFICIENT: i128 = 10_i128.pow(Decimal::MAX_DIGITS) - 1;

impl Decimal {
    pub const MAX_DIGITS: u32 = 38;
    pub const MAX_SCALE: u8 = 18;
    pub const ZERO: Self = Self {
        coefficient: 0,
        scale: 0,
    };

    /// `coefficient × 10^-scale`, normalized.
    pub fn new(coefficient: i128, scale: u8) -> Result<Self, Error> {
        if scale > Self::MAX_SCALE || !(-MAX_COEFFICIENT..=MAX_COEFFICIENT).contains(&coefficient) {
            return Err(Error::OutOfRange { what: "decimal" });
        }
        let (mut coefficient, mut scale) = (coefficient, scale);
        while scale > 0 && coefficient % 10 == 0 {
            coefficient /= 10;
            scale -= 1;
        }
        Ok(Self { coefficient, scale })
    }

    /// Admits only an already normalized pair, as a decoder must.
    pub(crate) fn from_canonical_parts(coefficient: i128, scale: u8) -> Result<Self, Error> {
        let decimal = Self::new(coefficient, scale)?;
        if decimal.scale != scale {
            return Err(Error::NonCanonical {
                reason: "decimal coefficient has trailing zeros",
            });
        }
        Ok(decimal)
    }

    pub const fn coefficient(self) -> i128 {
        self.coefficient
    }

    pub const fn scale(self) -> u8 {
        self.scale
    }

    /// `(integer part, fraction scaled to 18 digits)`; both carry the sign.
    fn split(self) -> (i128, i128) {
        let unit = 10_i128.pow(u32::from(self.scale));
        let fraction = self.coefficient % unit;
        let widen = 10_i128.pow(u32::from(Self::MAX_SCALE - self.scale));
        (self.coefficient / unit, fraction * widen)
    }
}

impl Ord for Decimal {
    fn cmp(&self, other: &Self) -> Ordering {
        self.split().cmp(&other.split())
    }
}

impl PartialOrd for Decimal {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let digits = self.coefficient.unsigned_abs().to_string();
        let sign = if self.coefficient < 0 { "-" } else { "" };
        let scale = usize::from(self.scale);
        if scale == 0 {
            return write!(f, "{sign}{digits}");
        }
        let padded = format!("{digits:0>width$}", width = scale + 1);
        let (integer, fraction) = padded.split_at(padded.len() - scale);
        write!(f, "{sign}{integer}.{fraction}")
    }
}

impl FromStr for Decimal {
    type Err = Error;

    /// Parses `[-+]digits[.digits]`; trailing zeros are normalized away.
    fn from_str(text: &str) -> Result<Self, Error> {
        let invalid = Error::InvalidText { what: "decimal" };
        let (negative, unsigned) = match text.as_bytes().first() {
            Some(b'-') => (true, &text[1..]),
            Some(b'+') => (false, &text[1..]),
            _ => (false, text),
        };
        let (integer, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
        let digits_only = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
        if integer.is_empty()
            || !digits_only(integer)
            || !digits_only(fraction)
            || (unsigned.contains('.') && fraction.is_empty())
        {
            return Err(invalid);
        }
        let scale =
            u8::try_from(fraction.len()).map_err(|_| Error::OutOfRange { what: "decimal" })?;
        let mut coefficient: i128 = 0;
        for byte in integer.bytes().chain(fraction.bytes()) {
            coefficient = coefficient
                .checked_mul(10)
                .and_then(|value| value.checked_add(i128::from(byte - b'0')))
                .ok_or(Error::OutOfRange { what: "decimal" })?;
        }
        Self::new(if negative { -coefficient } else { coefficient }, scale)
    }
}
