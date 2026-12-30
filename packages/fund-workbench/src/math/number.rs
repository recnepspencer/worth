//! Exact crossings between integers and binary64, and the one rounding rule.
use std::cmp::Ordering;

use super::error::MathError;

const TWO_POW_32: f64 = 4_294_967_296.0;
const TWO_POW_63: f64 = 9_223_372_036_854_775_808.0;

/// `numerator / denominator` rounded to the nearest integer, ties to even.
/// `denominator` must be positive.
pub(super) fn div_half_even(numerator: i128, denominator: i128) -> Result<i128, MathError> {
    let quotient = numerator
        .checked_div_euclid(denominator)
        .ok_or(MathError::Overflow)?;
    let remainder = numerator
        .checked_rem_euclid(denominator)
        .ok_or(MathError::Overflow)?;
    // Compared without doubling the remainder, which could overflow.
    let up = match remainder.cmp(&(denominator - remainder)) {
        Ordering::Less => false,
        Ordering::Equal => quotient.rem_euclid(2) == 1,
        Ordering::Greater => true,
    };
    quotient
        .checked_add(i128::from(up))
        .ok_or(MathError::Overflow)
}

pub(super) fn to_i64(value: i128) -> Result<i64, MathError> {
    i64::try_from(value).map_err(|_| MathError::Overflow)
}

/// The nearest binary64 to `value`. Both halves are exact, so only the
/// final addition rounds.
pub(super) fn f64_from_u64(value: u64) -> f64 {
    let [a, b, c, d, e, f, g, h] = value.to_be_bytes();
    f64::from(u32::from_be_bytes([a, b, c, d])) * TWO_POW_32
        + f64::from(u32::from_be_bytes([e, f, g, h]))
}

/// The nearest binary64 to `value`.
pub(super) fn f64_from_i64(value: i64) -> f64 {
    let magnitude = f64_from_u64(value.unsigned_abs());
    if value < 0 {
        -magnitude
    } else {
        magnitude
    }
}

/// `value` rounded to the nearest integer, ties to even.
pub(super) fn round_to_i64(value: f64) -> Result<i64, MathError> {
    if !value.is_finite() {
        return Err(MathError::NonFinite);
    }
    let rounded = value.round_ties_even();
    if !(-TWO_POW_63..TWO_POW_63).contains(&rounded) {
        return Err(MathError::Overflow);
    }
    if rounded == 0.0 {
        return Ok(0);
    }
    // A nonzero integer is a normal number: 1.fraction * 2^(exponent - 1023),
    // here read as the 53-bit significand * 2^(exponent - 1075).
    let bits = rounded.abs().to_bits();
    let exponent = bits >> 52;
    let significand = (bits & ((1 << 52) - 1)) | (1 << 52);
    let magnitude = if exponent >= 1075 {
        significand << (exponent - 1075)
    } else {
        significand >> (1075 - exponent)
    };
    let magnitude = i128::from(magnitude);
    to_i64(if rounded < 0.0 { -magnitude } else { magnitude })
}
