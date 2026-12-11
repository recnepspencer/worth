//! Runtime unit conversion for `quantity(value, unit)` and
//! `magnitude(quantity, unit)` over nonliteral values.
//!
//! Both scale the exact binary value by the unit's exact rational scale and
//! round once to binary64, the same contract literal folding uses.

use crate::error::{Detail, Error, ExpressionResult};
use crate::numeric::{scaled_ratio, Natural};
use crate::types::UnitScale;

use super::conversion::odd_decompose;

/// The magnitude of a canonical SI `quantity` expressed in a unit with `scale`.
pub(super) fn in_unit(quantity: f64, scale: UnitScale) -> ExpressionResult<f64> {
    let inverse = UnitScale {
        numerator: scale.denominator,
        denominator: scale.numerator,
        degree_power: -scale.degree_power,
    };
    to_canonical(quantity, inverse)
}

/// The canonical SI magnitude of `value` authored in a unit with `scale`.
pub(super) fn to_canonical(value: f64, scale: UnitScale) -> ExpressionResult<f64> {
    if value == 0.0 {
        return Ok(0.0);
    }
    let (mantissa, exponent) = odd_decompose(value.abs());
    let one = Natural::from_u128(1);
    let mantissa = Natural::from_u128(u128::from(mantissa));
    let (numerator, denominator) = if exponent >= 0 {
        (mantissa.shl(u64::from(exponent.unsigned_abs())), one)
    } else {
        (mantissa, one.shl(u64::from(exponent.unsigned_abs())))
    };
    let magnitude = scaled_ratio(numerator, denominator, scale).ok_or_else(|| {
        Error::new(Detail::ArithmeticOverflow(
            "the scaled quantity is not finite",
        ))
    })?;
    Ok(if value < 0.0 {
        -magnitude + 0.0
    } else {
        magnitude
    })
}
