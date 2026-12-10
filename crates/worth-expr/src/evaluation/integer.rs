//! Declared-width integers. Every result is checked against its width;
//! nothing wraps. Division truncates toward zero and the remainder takes the
//! dividend's sign.

use crate::error::{Detail, Error, ExpressionResult};
use crate::syntax::BinaryOp;
use crate::types::IntegerType;

pub(crate) fn fit(integer: IntegerType, value: Option<i128>) -> ExpressionResult<i128> {
    value
        .filter(|value| (integer.min()..=integer.max()).contains(value))
        .ok_or_else(|| {
            Error::new(Detail::ArithmeticOverflow(
                "integer result is outside its declared width",
            ))
        })
}

pub(crate) fn arithmetic(
    op: BinaryOp,
    integer: IntegerType,
    a: i128,
    b: i128,
) -> ExpressionResult<i128> {
    let value = match op {
        BinaryOp::Add => a.checked_add(b),
        BinaryOp::Subtract => a.checked_sub(b),
        BinaryOp::Multiply => a.checked_mul(b),
        BinaryOp::Divide | BinaryOp::Remainder if b == 0 => {
            return Err(Error::new(Detail::DivisionByZero));
        }
        BinaryOp::Divide => a.checked_div(b),
        BinaryOp::Remainder => a.checked_rem(b),
        BinaryOp::Less
        | BinaryOp::LessEqual
        | BinaryOp::Greater
        | BinaryOp::GreaterEqual
        | BinaryOp::Equal
        | BinaryOp::NotEqual
        | BinaryOp::And
        | BinaryOp::Or
        | BinaryOp::Coalesce => {
            return Err(Error::invariant(
                "admission types only arithmetic operators here",
            ));
        }
    };
    fit(integer, value)
}

pub(crate) fn negate(integer: IntegerType, value: i128) -> ExpressionResult<i128> {
    fit(integer, value.checked_neg())
}

pub(crate) fn abs(integer: IntegerType, value: i128) -> ExpressionResult<i128> {
    fit(integer, value.checked_abs())
}
