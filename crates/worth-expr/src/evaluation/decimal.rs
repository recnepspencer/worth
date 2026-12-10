//! Checked arithmetic over the value model's decimals: at most 38
//! significant digits and scale 0..=18.
//!
//! `+`, `-`, and `*` are exact or deny. Division and quantization round only
//! with an explicit mode, once. Binary floats never mediate decimal
//! arithmetic, comparison, or conversion.

use worth_value::Decimal;

use crate::error::{Detail, Error, ExpressionResult};
use crate::numeric::Natural;
use crate::types::ROUNDING_VARIANTS;

use super::invariant::Established;

/// Explicit rounding, in `Rounding` variant declaration order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rounding {
    NearestEven,
    TowardZero,
    TowardPositive,
    TowardNegative,
}

impl Rounding {
    /// Every mode at its declared variant index; the array length ties the
    /// modes to the declared variant names.
    const DECLARED: [Self; ROUNDING_VARIANTS.len()] = [
        Self::NearestEven,
        Self::TowardZero,
        Self::TowardPositive,
        Self::TowardNegative,
    ];

    /// The mode declared at `index`; `None` for an index no variant has.
    pub(crate) fn from_variant(index: u32) -> Option<Self> {
        let index = usize::try_from(index).ok()?;
        Self::DECLARED.get(index).copied()
    }
}

fn overflow() -> Error {
    Error::new(Detail::ArithmeticOverflow(
        "decimal result exceeds 38 digits or scale 18",
    ))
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
        return Ok(Decimal::ZERO);
    }
    while scale > 0 {
        let (quotient, remainder) = magnitude.divmod(&ten);
        if !remainder.is_zero() {
            break;
        }
        magnitude = quotient;
        scale -= 1;
    }
    let magnitude = magnitude
        .to_u128()
        .and_then(|value| i128::try_from(value).ok());
    let scale = u8::try_from(scale).ok();
    let (Some(magnitude), Some(scale)) = (magnitude, scale) else {
        return Err(overflow());
    };
    let coefficient = if wide.negative { -magnitude } else { magnitude };
    Decimal::new(coefficient, scale).map_err(|_| overflow())
}

fn aligned(a: Decimal, b: Decimal) -> (Wide, Wide, u32) {
    let scale = u32::from(a.scale().max(b.scale()));
    (
        widen(a.coefficient(), scale - u32::from(a.scale())),
        widen(b.coefficient(), scale - u32::from(b.scale())),
        scale,
    )
}

pub(crate) fn add(a: Decimal, b: Decimal) -> ExpressionResult<Decimal> {
    let (a, b, scale) = aligned(a, b);
    narrow(signed_add(a, b), scale)
}

pub(crate) fn subtract(a: Decimal, b: Decimal) -> ExpressionResult<Decimal> {
    add(a, negate(b)?)
}

pub(crate) fn multiply(a: Decimal, b: Decimal) -> ExpressionResult<Decimal> {
    let product = Wide {
        negative: (a.coefficient() < 0) != (b.coefficient() < 0),
        magnitude: Natural::from_u128(a.coefficient().unsigned_abs())
            .mul(&Natural::from_u128(b.coefficient().unsigned_abs())),
    };
    narrow(product, u32::from(a.scale()) + u32::from(b.scale()))
}

/// The coefficient bound is symmetric, so negation never leaves it.
pub(crate) fn negate(value: Decimal) -> ExpressionResult<Decimal> {
    let negated = Decimal::new(-value.coefficient(), value.scale()).ok();
    negated.established("decimal negation stays in range")
}

pub(crate) fn abs(value: Decimal) -> ExpressionResult<Decimal> {
    if value.coefficient() < 0 {
        negate(value)
    } else {
        Ok(value)
    }
}

fn check_scale(scale: i128) -> ExpressionResult<u32> {
    u32::try_from(scale)
        .ok()
        .filter(|scale| *scale <= u32::from(Decimal::MAX_SCALE))
        .ok_or_else(|| Error::new(Detail::ArithmeticDomain("decimal scale is outside 0..=18")))
}

/// `a / b` rounded once to `scale` digits by `mode`.
pub(crate) fn divide(
    a: Decimal,
    b: Decimal,
    scale: i128,
    mode: Rounding,
) -> ExpressionResult<Decimal> {
    let scale = check_scale(scale)?;
    let (ca, sa, cb, sb) = (a.coefficient(), a.scale(), b.coefficient(), b.scale());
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
pub(crate) fn quantize(value: Decimal, scale: i128, mode: Rounding) -> ExpressionResult<Decimal> {
    let scale = check_scale(scale)?;
    let (ca, sa) = (value.coefficient(), value.scale());
    if u32::from(sa) <= scale {
        return Ok(value);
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
