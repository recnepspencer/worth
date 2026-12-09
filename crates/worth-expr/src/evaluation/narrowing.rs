//! Single nearest-even roundings into binary floats, written out because an
//! `as` cast would perform them silently.
//!
//! Each conversion is bit-identical to the IEEE 754 conversion the
//! corresponding `as` cast performs: one rounding to nearest with ties to
//! even, gradual underflow, overflow to an infinity, and the sign of zero
//! kept. Expression floats are finite, so a NaN input never arrives; it maps
//! to the target's canonical NaN.

/// A binary interchange format's encoding parameters.
#[derive(Debug, Clone, Copy)]
struct Format {
    /// Significand bits, the implicit leading bit included.
    precision: u32,
    /// The weight of the smallest subnormal's only bit.
    min_bit: i32,
    /// The magnitude encoding of infinity.
    infinity: u128,
}

const BINARY32: Format = Format {
    precision: 24,
    min_bit: -149,
    infinity: 0x7f80_0000,
};

const BINARY64: Format = Format {
    precision: 53,
    min_bit: -1074,
    infinity: 0x7ff0_0000_0000_0000,
};

/// `value as f64`.
pub(super) fn i128_to_f64(value: i128) -> f64 {
    let magnitude = round(value.unsigned_abs(), 0, BINARY64);
    f64::from_bits(signed_bits64(value < 0, magnitude))
}

/// `value as f32`: one rounding straight from the integer, never through
/// binary64.
pub(super) fn i128_to_f32(value: i128) -> f32 {
    let magnitude = round(value.unsigned_abs(), 0, BINARY32);
    f32::from_bits(signed_bits32(value < 0, magnitude))
}

/// `value as f32`.
pub(super) fn f64_to_f32(value: f64) -> f32 {
    if value.is_nan() {
        return f32::NAN;
    }
    let negative = value.is_sign_negative();
    if value.is_infinite() {
        return f32::from_bits(signed_bits32(negative, BINARY32.infinity));
    }
    let (significand, exponent) = binary64_parts(value);
    f32::from_bits(signed_bits32(
        negative,
        round(u128::from(significand), exponent, BINARY32),
    ))
}

/// `|value| = significand * 2^exponent` for a finite binary64, subnormals
/// included.
pub(super) fn binary64_parts(value: f64) -> (u64, i32) {
    let bits = value.to_bits();
    let fraction = bits & ((1 << 52) - 1);
    // The 11-bit biased exponent sits below the sign in the top 12 bits.
    let [low, high, ..] = (bits >> 52).to_le_bytes();
    let biased = i32::from(u16::from_le_bytes([low, high]) & 0x7ff);
    match biased {
        0 => (fraction, -1074),
        _ => (fraction | (1 << 52), biased - 1075),
    }
}

/// The magnitude encoding of `significand * 2^exponent` rounded once into
/// `format`, saturated at infinity.
///
/// With `q` the rounded significand at last-bit weight `lsb`, the encoding
/// is `(lsb - min_bit) * 2^(precision - 1) + q`: a normal significand's
/// implicit bit carries the exponent field up by one, a subnormal has
/// `lsb == min_bit`, and a rounding carry into the next binade lands on the
/// next exponent's encoding.
fn round(significand: u128, exponent: i32, format: Format) -> u128 {
    if significand == 0 {
        return 0;
    }
    let leading = exponent.saturating_add_unsigned(significand.ilog2());
    let fraction_bits = format.precision - 1;
    let lsb = leading
        .saturating_sub_unsigned(fraction_bits)
        .max(format.min_bit);
    let dropped = lsb.saturating_sub(exponent);
    let quotient = if dropped <= 0 {
        // Exact: the significand gains low zero bits and stays below
        // `2^precision`.
        significand << dropped.unsigned_abs()
    } else {
        nearest_even(significand, dropped.unsigned_abs())
    };
    let exponent_field = u128::from(lsb.saturating_sub(format.min_bit).unsigned_abs());
    ((exponent_field << fraction_bits) + quotient).min(format.infinity)
}

/// `value / 2^dropped` rounded to nearest, ties to even.
fn nearest_even(value: u128, dropped: u32) -> u128 {
    if dropped >= u128::BITS {
        // `value < 2^128 <= 2^(dropped - 1)`: below half, rounds to zero.
        return 0;
    }
    let quotient = value >> dropped;
    let remainder = value & ((1 << dropped) - 1);
    let half = 1 << (dropped - 1);
    let up = remainder > half || (remainder == half && quotient & 1 == 1);
    quotient + u128::from(up)
}

fn signed_bits64(negative: bool, magnitude: u128) -> u64 {
    let sign = if negative { 1 << 63 } else { 0 };
    // `round` saturates at the binary64 infinity, which fits 63 bits.
    sign | u64::try_from(magnitude).unwrap_or(0x7ff0_0000_0000_0000)
}

fn signed_bits32(negative: bool, magnitude: u128) -> u32 {
    let sign = if negative { 1 << 31 } else { 0 };
    // `round` saturates at the binary32 infinity, which fits 31 bits.
    sign | u32::try_from(magnitude).unwrap_or(0x7f80_0000)
}
