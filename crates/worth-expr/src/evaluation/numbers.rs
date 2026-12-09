//! Typed numeric operations over evaluation values. Admission fixed every
//! operand type, so each operation dispatches on its node's type alone.

use super::conversion::{bits_to_integer, exact_cast, rounded_cast, Number, Target};
use super::{decimal, float, integer};
use crate::builtins::Builtin;
use crate::error::{Error, ExpressionResult};
use crate::syntax::BinaryOp;
use crate::types::{ExpressionType, IntegerType};

use super::invariant::Established;
use super::value::{ExpressionValue, Repr};

/// The representation a numeric type evaluates in.
#[derive(Debug, Clone, Copy)]
enum Numeric {
    Integer(IntegerType),
    Float32,
    Float64,
    Quantity,
    Decimal,
}

/// `ty` as a numeric type; `fact` names why admission made it one.
fn numeric(ty: &ExpressionType, fact: &'static str) -> ExpressionResult<Numeric> {
    Ok(match ty {
        ExpressionType::Integer(width) => Numeric::Integer(*width),
        ExpressionType::Float32 => Numeric::Float32,
        ExpressionType::Float64 => Numeric::Float64,
        ExpressionType::Quantity(_) => Numeric::Quantity,
        ExpressionType::Decimal => Numeric::Decimal,
        ExpressionType::Bool
        | ExpressionType::String
        | ExpressionType::Bytes
        | ExpressionType::Id(_)
        | ExpressionType::Enum(_)
        | ExpressionType::Record(_)
        | ExpressionType::Option(_)
        | ExpressionType::List(_)
        | ExpressionType::Map(..)
        | ExpressionType::MapEntry(..)
        | ExpressionType::Bits(_)
        | ExpressionType::Logic4(_)
        | ExpressionType::Date => return Err(Error::invariant(fact)),
    })
}

pub(super) fn float32(value: f32) -> ExpressionValue {
    ExpressionValue(Repr::Float32(value.to_bits()))
}

pub(super) fn float64(value: f64) -> ExpressionValue {
    ExpressionValue(Repr::Float64(value.to_bits()))
}

pub(super) fn quantity(value: f64) -> ExpressionValue {
    ExpressionValue(Repr::Quantity(value.to_bits()))
}

pub(super) fn decimal_value((coefficient, scale): decimal::Decimal) -> ExpressionValue {
    ExpressionValue(Repr::Decimal { coefficient, scale })
}

pub(super) fn integer_of(value: &ExpressionValue) -> ExpressionResult<i128> {
    value
        .as_integer()
        .established("admission typed this operand as an integer")
}

pub(super) fn decimal_of(value: &ExpressionValue) -> ExpressionResult<decimal::Decimal> {
    let Repr::Decimal { coefficient, scale } = value.0 else {
        return Err(Error::invariant(
            "admission typed this operand as a decimal",
        ));
    };
    Ok((coefficient, scale))
}

fn float32_of(value: &ExpressionValue) -> ExpressionResult<f32> {
    value
        .as_f32()
        .established("admission typed this operand as Float32")
}

/// A Float64 value or a quantity's canonical magnitude.
pub(super) fn magnitude_of(value: &ExpressionValue) -> ExpressionResult<f64> {
    value
        .as_f64()
        .or_else(|| value.as_quantity())
        .established("admission typed this operand as Float64 or a quantity")
}

/// The additive identity `sum` folds from.
pub(super) fn zero(ty: &ExpressionType) -> ExpressionResult<ExpressionValue> {
    Ok(match numeric(ty, "admission sums only numeric lists")? {
        Numeric::Integer(_) => ExpressionValue::integer(0),
        Numeric::Float32 => float32(0.0),
        Numeric::Float64 => float64(0.0),
        Numeric::Decimal => decimal_value((0, 0)),
        Numeric::Quantity => quantity(0.0),
    })
}

/// `a op b` for an arithmetic operator whose result has type `ty`.
pub(super) fn arithmetic(
    op: BinaryOp,
    ty: &ExpressionType,
    a: &ExpressionValue,
    b: &ExpressionValue,
) -> ExpressionResult<ExpressionValue> {
    Ok(
        match numeric(ty, "admission types arithmetic only over numbers")? {
            Numeric::Integer(width) => {
                let value = integer::arithmetic(op, width, integer_of(a)?, integer_of(b)?)?;
                ExpressionValue::integer(value)
            }
            Numeric::Float32 => float32(float::arithmetic(op, float32_of(a)?, float32_of(b)?)?),
            Numeric::Float64 => float64(float::arithmetic(op, magnitude_of(a)?, magnitude_of(b)?)?),
            Numeric::Quantity => {
                quantity(float::arithmetic(op, magnitude_of(a)?, magnitude_of(b)?)?)
            }
            Numeric::Decimal => {
                decimal_value(decimal_arithmetic(op, decimal_of(a)?, decimal_of(b)?)?)
            }
        },
    )
}

fn decimal_arithmetic(
    op: BinaryOp,
    a: decimal::Decimal,
    b: decimal::Decimal,
) -> ExpressionResult<decimal::Decimal> {
    match op {
        BinaryOp::Add => decimal::add(a, b),
        BinaryOp::Subtract => decimal::subtract(a, b),
        BinaryOp::Multiply => decimal::multiply(a, b),
        BinaryOp::Divide
        | BinaryOp::Remainder
        | BinaryOp::Less
        | BinaryOp::LessEqual
        | BinaryOp::Greater
        | BinaryOp::GreaterEqual
        | BinaryOp::Equal
        | BinaryOp::NotEqual
        | BinaryOp::And
        | BinaryOp::Or
        | BinaryOp::Coalesce => Err(Error::invariant(
            "admission gives decimals no other arithmetic operator",
        )),
    }
}

pub(super) fn negate(
    ty: &ExpressionType,
    value: &ExpressionValue,
) -> ExpressionResult<ExpressionValue> {
    Ok(
        match numeric(ty, "admission negates only signed numbers")? {
            Numeric::Integer(width) => {
                ExpressionValue::integer(integer::negate(width, integer_of(value)?)?)
            }
            Numeric::Float32 => float32(float::negate(float32_of(value)?)),
            Numeric::Float64 => float64(float::negate(magnitude_of(value)?)),
            Numeric::Quantity => quantity(float::negate(magnitude_of(value)?)),
            Numeric::Decimal => decimal_value(decimal::negate(decimal_of(value)?)),
        },
    )
}

pub(super) fn abs(
    ty: &ExpressionType,
    value: &ExpressionValue,
) -> ExpressionResult<ExpressionValue> {
    Ok(
        match numeric(ty, "admission takes abs only of signed numbers")? {
            Numeric::Integer(width) => {
                ExpressionValue::integer(integer::abs(width, integer_of(value)?)?)
            }
            Numeric::Float32 => float32(float::abs(float32_of(value)?)),
            Numeric::Float64 => float64(float::abs(magnitude_of(value)?)),
            Numeric::Quantity => quantity(float::abs(magnitude_of(value)?)),
            Numeric::Decimal => decimal_value(decimal::abs(decimal_of(value)?)),
        },
    )
}

pub(super) fn sqrt(
    ty: &ExpressionType,
    value: &ExpressionValue,
) -> ExpressionResult<ExpressionValue> {
    const FLOATS_ONLY: &str = "admission takes square roots only of floats and quantities";
    Ok(match numeric(ty, FLOATS_ONLY)? {
        Numeric::Float32 => float32(float::sqrt(float32_of(value)?)?),
        Numeric::Float64 => float64(float::sqrt(magnitude_of(value)?)?),
        Numeric::Quantity => quantity(float::sqrt(magnitude_of(value)?)?),
        Numeric::Integer(_) | Numeric::Decimal => return Err(Error::invariant(FLOATS_ONLY)),
    })
}

fn number(value: &ExpressionValue) -> ExpressionResult<Number> {
    let integer = value.as_integer().map(Number::Integer);
    integer
        .or_else(|| value.as_f32().map(Number::Float32))
        .or_else(|| value.as_f64().map(Number::Float64))
        .or_else(|| decimal_of(value).ok().map(Number::Decimal))
        .established("admission casts only numbers")
}

fn target(ty: &ExpressionType) -> ExpressionResult<Target> {
    const NUMBERS_ONLY: &str = "admission casts only into numbers";
    Ok(match numeric(ty, NUMBERS_ONLY)? {
        Numeric::Integer(width) => Target::Integer(width),
        Numeric::Float32 => Target::Float32,
        Numeric::Float64 => Target::Float64,
        Numeric::Decimal => Target::Decimal,
        Numeric::Quantity => return Err(Error::invariant(NUMBERS_ONLY)),
    })
}

/// `exact_cast` or `rounded_cast` of `value` into `ty`.
pub(super) fn cast(
    builtin: Builtin,
    ty: &ExpressionType,
    value: &ExpressionValue,
) -> ExpressionResult<ExpressionValue> {
    if let (Some((_, limbs)), ExpressionType::Integer(width)) = (value.as_bits(), ty) {
        return Ok(ExpressionValue::integer(bits_to_integer(limbs, *width)?));
    }
    let converted = if builtin == Builtin::RoundedCast {
        rounded_cast(number(value)?, target(ty)?)?
    } else {
        exact_cast(number(value)?, target(ty)?)?
    };
    Ok(match converted {
        Number::Integer(value) => ExpressionValue::integer(value),
        Number::Float32(value) => float32(value),
        Number::Float64(value) => float64(value),
        Number::Decimal(value) => decimal_value(value),
    })
}
