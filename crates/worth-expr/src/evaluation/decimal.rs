//! Checked base-10 decimals: at most 38 significant digits and scale 0..=18.
//!
//! `+`, `-`, and `*` are exact or deny. Division and quantization round only
//! with an explicit mode, once. Binary floats never mediate decimal
//! arithmetic, comparison, or conversion.

use std::cmp::Ordering;

use crate::error::{Detail, Error, ExpressionResult};
use crate::numeric::Natural;

/// A normalized decimal: `coefficient * 10^-scale` with no redundant zeros.
pub(crate) type Decimal = (i128, u8);

/// Coefficients stay below `10^38`.
const COEFFICIENT_LIMIT: u128 = 100_000_000_000_000_000_000_000_000_000_000_000_000;
const MAX_SCALE: u32 = 18;

/// Explicit rounding, in `Rounding` variant declaration order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rounding {
    NearestEven,
    TowardZero,
    TowardPositive,
    TowardNegative,
}

impl Rounding {
    pub(crate) fn from_variant(index: u32) -> Self {
        match index {
            0 => Self::NearestEven,
            1 => Self::TowardZero,
            2 => Self::TowardPositive,
            _ => Self::TowardNegative,
        }
    }
}

fn overflow() -> Error {
    Error::new(Detail::ArithmeticOverflow(
        "decimal result exceeds 38 digits or scale 18",
    ))
}

/// Strips redundant trailing zeros, then applies the value model's digit and
/// scale bounds; `None` outside them.
pub(crate) fn normalized(mut coefficient: i128, mut scale: u8) -> Option<Decimal> {
    while scale > 0 && coefficient % 10 == 0 {
        coefficient /= 10;
        scale -= 1;
    }
    let decimal = worth_value::Decimal::new(coefficient, scale).ok()?;
    Some((decimal.coefficient(), decimal.scale()))
}

/// An exact signed magnitude at an implied decimal scale.
struct Wide {
    negative: bool,
    magnitude: Natural,
}

fn ten_pow(exponent: u32) -> Natural {
    Natural::from_u128(10).pow(exponent)
}

fn widen(coefficient: i128, by: u32) -> Wide {
    Wide {
        negative: coefficient < 0,
        magnitude: Natural::from_u128(coefficient.unsigned_abs()).mul(&ten_pow(by)),
    }
}

fn signed_add(a: Wide, b: Wide) -> Wide {
    if a.negative == b.negative {
        return Wide {
            negative: a.negative,
            magnitude: a.magnitude.add(&b.magnitude),
        };
    }
    let (mut larger, smaller) = if a.magnitude >= b.magnitude {
        (a, b)
    } else {
        (b, a)
    };
    larger.magnitude.sub_assign(&smaller.magnitude);
    larger
}

/// Strips trailing zeros from an exact result, then checks the bounds.
fn narrow(wide: Wide, mut scale: u32) -> ExpressionResult<Decimal> {
    let ten = Natural::from_u128(10);
    let mut magnitude = wide.magnitude;
    if magnitude.is_zero() {
        return Ok((0, 0));
    }
    while scale > 0 {
        let (quotient, remainder) = magnitude.divmod(&ten);
        if !remainder.is_zero() {
            break;
        }
        magnitude = quotient;
        scale -= 1;
    }
    // Below the coefficient limit and at most the maximum scale, both
    // conversions are exact; outside them the result overflows.
    let value = magnitude
        .to_u128()
        .filter(|value| *value < COEFFICIENT_LIMIT)
        .and_then(|value| i128::try_from(value).ok())
        .ok_or_else(overflow)?;
    let scale = u8::try_from(scale)
        .ok()
        .filter(|_| scale <= MAX_SCALE)
        .ok_or_else(overflow)?;
    Ok((if wide.negative { -value } else { value }, scale))
}

fn aligned((ca, sa): Decimal, (cb, sb): Decimal) -> (Wide, Wide, u32) {
    let scale = u32::from(sa.max(sb));
    (
        widen(ca, scale - u32::from(sa)),
        widen(cb, scale - u32::from(sb)),
        scale,
    )
}

pub(crate) fn add(a: Decimal, b: Decimal) -> ExpressionResult<Decimal> {
    let (a, b, scale) = aligned(a, b);
    narrow(signed_add(a, b), scale)
}

pub(crate) fn subtract(a: Decimal, (cb, sb): Decimal) -> ExpressionResult<Decimal> {
    add(a, (-cb, sb))
}

pub(crate) fn multiply((ca, sa): Decimal, (cb, sb): Decimal) -> ExpressionResult<Decimal> {
    let product = Wide {
        negative: (ca < 0) != (cb < 0),
        magnitude: Natural::from_u128(ca.unsigned_abs())
            .mul(&Natural::from_u128(cb.unsigned_abs())),
    };
    narrow(product, u32::from(sa) + u32::from(sb))
}

pub(crate) fn negate((coefficient, scale): Decimal) -> Decimal {
    (-coefficient, scale)
}

pub(crate) fn abs((coefficient, scale): Decimal) -> Decimal {
    (coefficient.abs(), scale)
}

/// Exact numeric order.
pub(crate) fn compare(a: Decimal, b: Decimal) -> Ordering {
    let (a, b, _) = aligned(a, b);
    let a_negative = a.negative && !a.magnitude.is_zero();
    let b_negative = b.negative && !b.magnitude.is_zero();
    match (a_negative, b_negative) {
        (false, true) => Ordering::Greater,
        (true, false) => Ordering::Less,
        (false, false) => a.magnitude.cmp(&b.magnitude),
        (true, true) => b.magnitude.cmp(&a.magnitude),
    }
}

fn check_scale(scale: i128) -> ExpressionResult<u32> {
    u32::try_from(scale)
        .ok()
        .filter(|scale| *scale <= MAX_SCALE)
        .ok_or_else(|| Error::new(Detail::ArithmeticDomain("decimal scale is outside 0..=18")))
}

/// `a / b` rounded once to `scale` digits by `mode`.
pub(crate) fn divide(
    (ca, sa): Decimal,
    (cb, sb): Decimal,
    scale: i128,
    mode: Rounding,
) -> ExpressionResult<Decimal> {
    let scale = check_scale(scale)?;
    if cb == 0 {
        return Err(Error::new(Detail::DivisionByZero));
    }
    let numerator = Natural::from_u128(ca.unsigned_abs()).mul(&ten_pow(u32::from(sb) + scale));
    let denominator = Natural::from_u128(cb.unsigned_abs()).mul(&ten_pow(u32::from(sa)));
    let negative = (ca < 0) != (cb < 0);
    let (quotient, remainder) = numerator.divmod(&denominator);
    let magnitude = round(quotient, &remainder, &denominator, negative, mode);
    narrow(
        Wide {
            negative,
            magnitude,
        },
        scale,
    )
}

/// `a` rounded once to at most `scale` digits by `mode`.
pub(crate) fn quantize(
    (ca, sa): Decimal,
    scale: i128,
    mode: Rounding,
) -> ExpressionResult<Decimal> {
    let scale = check_scale(scale)?;
    if u32::from(sa) <= scale {
        return Ok((ca, sa));
    }
    let divisor = ten_pow(u32::from(sa) - scale);
    let negative = ca < 0;
    let (quotient, remainder) = Natural::from_u128(ca.unsigned_abs()).divmod(&divisor);
    let magnitude = round(quotient, &remainder, &divisor, negative, mode);
    narrow(
        Wide {
            negative,
            magnitude,
        },
        scale,
    )
}

/// Rounds the magnitude `quotient + remainder / divisor` of a value whose
/// sign is `negative`.
fn round(
    quotient: Natural,
    remainder: &Natural,
    divisor: &Natural,
    negative: bool,
    mode: Rounding,
) -> Natural {
    if remainder.is_zero() {
        return quotient;
    }
    let away = match mode {
        Rounding::NearestEven => {
            let twice = remainder.shl(1);
            twice > *divisor || (twice == *divisor && quotient.is_odd())
        }
        Rounding::TowardZero => false,
        Rounding::TowardPositive => !negative,
        Rounding::TowardNegative => negative,
    };
    if away {
        quotient.add(&Natural::from_u128(1))
    } else {
        quotient
    }
}
