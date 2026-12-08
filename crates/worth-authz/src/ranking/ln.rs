//! A natural logarithm computed with correctly rounded IEEE-754 operations
//! only, so every platform produces the same bits.
//!
//! `f64::ln` defers to the platform's math library, whose last-bit rounding
//! varies; a ranking that must be bitwise reproducible cannot use it.

const LN_2: f64 = std::f64::consts::LN_2;
const SQRT_2: f64 = std::f64::consts::SQRT_2;
/// Odd terms of `atanh` the series sums; with `|s| < 0.172` the first omitted
/// term is below `2^-60` of the result.
const SERIES_TERMS: u32 = 12;

/// `ln(x)` for finite `x >= 1`, the only domain ranking uses.
pub(crate) fn ln(x: f64) -> f64 {
    debug_assert!(
        x.is_finite() && x >= 1.0,
        "ln is defined here only on [1, inf), not {x}"
    );
    // x = m * 2^e with m in [1, 2), then m moved into [sqrt(1/2), sqrt(2)).
    let bits = x.to_bits();
    let mut exponent = ((bits >> 52) & 0x7ff) as i64 - 1023;
    let mut mantissa = f64::from_bits((bits & ((1 << 52) - 1)) | (1023 << 52));
    if mantissa > SQRT_2 {
        mantissa /= 2.0;
        exponent += 1;
    }
    // ln(m) = 2 atanh(s) with s = (m - 1) / (m + 1).
    let s = (mantissa - 1.0) / (mantissa + 1.0);
    let square = s * s;
    let mut power = s;
    let mut series = 0.0;
    for term in 0..SERIES_TERMS {
        series += power / f64::from(2 * term + 1);
        power *= square;
    }
    2.0 * series + exponent as f64 * LN_2
}
