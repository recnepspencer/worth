//! Exact numeric helpers: single nearest-even rounding of exact rationals.

mod natural;

use natural::low_limb;
pub(crate) use natural::Natural;

use super::syntax::DecimalText;
use super::types::{UnitScale, DEGREE_IN_RADIANS};

/// Literal magnitudes past these bounds are denied rather than computed.
const MAX_LITERAL_DIGITS: usize = 800;
const MAX_LITERAL_EXPONENT: u32 = 2_000;
const MAX_DEGREE_POWER: u32 = 16;

/// An IEEE binary interchange format: significand precision and exponent
/// range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BinaryFormat {
    /// Significand bits, the implicit leading bit included.
    precision: i64,
    /// The largest unbiased exponent of a finite value.
    max_exponent: i64,
    /// The exponent of the smallest subnormal's only bit.
    min_bit: i64,
}

impl BinaryFormat {
    pub(crate) const BINARY32: Self = Self {
        precision: 24,
        max_exponent: 127,
        min_bit: -149,
    };
    pub(crate) const BINARY64: Self = Self {
        precision: 53,
        max_exponent: 1023,
        min_bit: -1074,
    };

    /// The largest finite value, as a binary64.
    fn max_value(self) -> f64 {
        if self == Self::BINARY32 {
            f64::from(f32::MAX)
        } else {
            f64::MAX
        }
    }
}

/// Rounds `numerator / denominator` once to `format`, nearest with ties to
/// even, with gradual underflow. The result is exact in `format` and returned
/// as the binary64 holding it. `None` when the result overflows.
pub(crate) fn round_ratio(
    numerator: &Natural,
    denominator: &Natural,
    format: BinaryFormat,
) -> Option<f64> {
    if numerator.is_zero() {
        return Some(0.0);
    }
    let estimate = signed_bit_len(numerator) - signed_bit_len(denominator);
    let at_least_estimate = if estimate >= 0 {
        *numerator >= denominator.shl(estimate.unsigned_abs())
    } else {
        numerator.shl(estimate.unsigned_abs()) >= *denominator
    };
    let exponent = if at_least_estimate {
        estimate
    } else {
        estimate - 1
    };
    if exponent > format.max_exponent {
        return None;
    }
    let lsb = (exponent - (format.precision - 1)).max(format.min_bit);
    let (dividend, divisor) = if lsb < 0 {
        (numerator.shl(lsb.unsigned_abs()), denominator.clone())
    } else {
        (numerator.clone(), denominator.shl(lsb.unsigned_abs()))
    };
    let (mut quotient, remainder) = divide_small_quotient(dividend, &divisor);
    let twice = remainder.shl(1);
    if twice > divisor || (twice == divisor && quotient & 1 == 1) {
        quotient += 1;
    }
    // Rounding up can carry into the next binade, past the largest finite
    // value; the scaled product itself is exact in binary64.
    let value = u64_to_f64(quotient) * power_of_two(lsb);
    (value <= format.max_value()).then_some(value)
}

/// Long division whose quotient is known to fit in 54 bits.
fn divide_small_quotient(mut remainder: Natural, divisor: &Natural) -> (u64, Natural) {
    // A divisor longer than the remainder leaves the quotient zero.
    let shift = remainder.bit_len().checked_sub(divisor.bit_len());
    let mut quotient = 0_u64;
    for bit in shift.map(|shift| (0..=shift).rev()).into_iter().flatten() {
        let shifted = divisor.shl(bit);
        if remainder >= shifted {
            remainder.sub_assign(&shifted);
            quotient |= 1 << bit;
        }
    }
    (quotient, remainder)
}

/// `2^exponent` for `-1074 <= exponent <= 1023`.
fn power_of_two(exponent: i64) -> f64 {
    if exponent >= -1022 {
        // The biased exponent `exponent + 1023` is positive here.
        f64::from_bits((exponent + 1023).unsigned_abs() << 52)
    } else {
        f64::from_bits(1 << (exponent + 1074))
    }
}

/// `value` rounded once to binary64, as `value as f64` would round: both
/// halves convert exactly, so the sum is the only rounding.
fn u64_to_f64(value: u64) -> f64 {
    let high = f64::from(low_limb(value >> 32));
    let low = f64::from(low_limb(value));
    high * 4_294_967_296.0 + low
}

/// A bit length as a signed exponent. Lengths are bounded by memory, far
/// below `i64::MAX`, so the saturation never applies.
fn signed_bit_len(value: &Natural) -> i64 {
    i64::try_from(value.bit_len()).unwrap_or(i64::MAX)
}

/// The canonical SI magnitude of `±decimal` authored in a unit with `scale`,
/// rounded once. `None` when the literal is out of range or the result is
/// not finite.
pub(crate) fn scaled_decimal(
    decimal: &DecimalText,
    negative: bool,
    scale: UnitScale,
) -> Option<f64> {
    if decimal.digits().len() > MAX_LITERAL_DIGITS
        || decimal.exponent().unsigned_abs() > MAX_LITERAL_EXPONENT
    {
        return None;
    }
    let ten = Natural::from_u128(10);
    let exponent = decimal.exponent();
    let numerator =
        Natural::from_decimal(decimal.digits())?.mul(&ten.pow(exponent.max(0).unsigned_abs()));
    let denominator = ten.pow(exponent.min(0).unsigned_abs());
    let magnitude = scaled_ratio(numerator, denominator, scale)?;
    Some(if negative {
        -magnitude + 0.0
    } else {
        magnitude
    })
}

/// `numerator / denominator` in a unit with `scale`, as a canonical SI
/// binary64 magnitude rounded once. `None` when the result is not finite.
pub(crate) fn scaled_ratio(
    numerator: Natural,
    denominator: Natural,
    scale: UnitScale,
) -> Option<f64> {
    if u32::from(scale.degree_power.unsigned_abs()) > MAX_DEGREE_POWER {
        return None;
    }
    let mut numerator = numerator.mul(&Natural::from_u128(scale.numerator));
    let mut denominator = denominator.mul(&Natural::from_u128(scale.denominator));
    let (mantissa, binary_exponent) = decompose(DEGREE_IN_RADIANS);
    let power = u32::from(scale.degree_power.unsigned_abs());
    let mantissa = Natural::from_u128(u128::from(mantissa)).pow(power);
    let shift = u64::from(binary_exponent.unsigned_abs()) * u64::from(power);
    // The degree constant is below one, so its binary exponent is negative.
    if scale.degree_power > 0 {
        numerator = numerator.mul(&mantissa);
        denominator = denominator.shl(shift);
    } else {
        numerator = numerator.shl(shift);
        denominator = denominator.mul(&mantissa);
    }
    round_ratio(&numerator, &denominator, BinaryFormat::BINARY64)
}

/// `value = mantissa * 2^exponent` for a positive normal binary64.
fn decompose(value: f64) -> (u64, i32) {
    let bits = value.to_bits();
    let [low, high, ..] = (bits >> 52).to_le_bytes();
    let biased = i32::from(u16::from_le_bytes([low, high]) & 0x7ff);
    ((bits & ((1 << 52) - 1)) | (1 << 52), biased - 1075)
}
