//! `Bits<N>` and `Logic4<N>` builtins over evaluation values. Their work is
//! the static per-limb cost the apply step already charged; each allocates
//! its result planes.

use super::digital::{self, Logic, Plane};
use crate::builtins::Builtin;
use crate::error::{Error, ExpressionResult};
use crate::types::ExpressionType;

use super::cost::planes;
use super::invariant::Established;
use super::meter::EvaluationMeter;
use super::numbers::integer_of;
use super::value::{ExpressionValue, Repr};

/// `(width, value plane, unknown plane)`; Bits have no unknown plane.
fn split(value: &ExpressionValue) -> ExpressionResult<(u32, &[u64], Option<&[u64]>)> {
    if let Some((width, value, unknown)) = value.as_logic4() {
        return Ok((width, value, Some(unknown)));
    }
    let (width, limbs) = value
        .as_bits()
        .established("admission applies bus builtins only to buses")?;
    Ok((width, limbs, None))
}

fn logic(value: &ExpressionValue) -> ExpressionResult<Logic<'_>> {
    let (_, value, unknown) = value
        .as_logic4()
        .established("admission typed this operand as Logic4")?;
    Ok((value, unknown))
}

/// The value plane of a bus.
fn plane(value: &ExpressionValue) -> ExpressionResult<&[u64]> {
    split(value).map(|(_, plane, _)| plane)
}

/// Applies `plane` to the value plane and, for Logic4, the unknown plane.
fn each(
    value: &ExpressionValue,
    plane: impl Fn(&[u64]) -> Plane,
) -> ExpressionResult<(Plane, Option<Plane>)> {
    let (_, value, unknown) = split(value)?;
    Ok((plane(value), unknown.map(plane)))
}

/// The `N` arguments admission fixed for a bus builtin.
fn operands<const N: usize>(values: &[ExpressionValue]) -> ExpressionResult<&[ExpressionValue; N]> {
    <&[ExpressionValue; N]>::try_from(values)
        .ok()
        .established("admission fixes each bus builtin's arity")
}

/// A two-operand bitwise gate: the binary rule over Bits, the four-state
/// rule over Logic4.
fn gate(
    width: u32,
    is_logic: bool,
    values: &[ExpressionValue],
    binary: fn(&[u64], &[u64]) -> Plane,
    four_state: fn(u32, Logic, Logic) -> (Plane, Plane),
) -> ExpressionResult<(Plane, Option<Plane>)> {
    let [a, b] = operands(values)?;
    if is_logic {
        let (value, unknown) = four_state(width, logic(a)?, logic(b)?);
        Ok((value, Some(unknown)))
    } else {
        Ok((binary(plane(a)?, plane(b)?), None))
    }
}

pub(super) fn bus(
    builtin: Builtin,
    ty: &ExpressionType,
    values: &[ExpressionValue],
    meter: &mut EvaluationMeter,
) -> ExpressionResult<ExpressionValue> {
    if builtin == Builtin::CaseEqual {
        // Equal widths, value planes, and unknown planes.
        let [a, b] = operands(values)?;
        return Ok(ExpressionValue::bool(a == b));
    }
    let (ExpressionType::Bits(width) | ExpressionType::Logic4(width)) = ty else {
        return Err(Error::invariant("admission gives bus builtins bus results"));
    };
    let (width, is_logic) = (*width, matches!(ty, ExpressionType::Logic4(_)));
    meter.allocate(8 * planes(ty))?;
    let (value, unknown) = match builtin {
        Builtin::ToBits => {
            let [integer] = operands(values)?;
            (digital::to_bits(integer_of(integer)?, width)?, None)
        }
        Builtin::Truncate => {
            let [bus] = operands(values)?;
            each(bus, |plane| digital::slice(plane, 0, width))?
        }
        Builtin::Extend => {
            let [bus] = operands(values)?;
            each(bus, |plane| digital::extend(plane, width))?
        }
        Builtin::BitSlice { low } => {
            let [bus] = operands(values)?;
            each(bus, |plane| digital::slice(plane, low, width))?
        }
        Builtin::Concat => {
            let [high, low] = operands(values)?;
            let ((low_width, low, low_unknown), (_, high, high_unknown)) =
                (split(low)?, split(high)?);
            let join = |high, low| digital::concat(high, low, low_width, width);
            (
                join(high, low),
                high_unknown.zip(low_unknown).map(|(h, l)| join(h, l)),
            )
        }
        Builtin::ShiftLeft | Builtin::ShiftRight => {
            let [bus, count] = operands(values)?;
            let (plane, count) = (plane(bus)?, integer_of(count)?);
            let shifted = if builtin == Builtin::ShiftLeft {
                digital::shift_left(width, plane, count)?
            } else {
                digital::shift_right(width, plane, count)?
            };
            (shifted, None)
        }
        Builtin::BitsAdd | Builtin::WrappingAdd => {
            let [a, b] = operands(values)?;
            let wrapping = builtin == Builtin::WrappingAdd;
            (digital::add(width, plane(a)?, plane(b)?, wrapping)?, None)
        }
        Builtin::LogicEq => {
            let [a, b] = operands(values)?;
            let (value, unknown) = digital::logic_eq(logic(a)?, logic(b)?);
            (vec![value], Some(vec![unknown]))
        }
        Builtin::Mux => {
            let [select, one, zero] = operands(values)?;
            let (select_value, select_unknown) = logic(select)?;
            let select = select_value.first().zip(select_unknown.first());
            let (value, unknown) = select.established("a Logic4 select has one limb")?;
            let (value, unknown) =
                digital::mux(width, (*value, *unknown), logic(one)?, logic(zero)?);
            (value, Some(unknown))
        }
        Builtin::BitNot if is_logic => {
            let [bus] = operands(values)?;
            let (value, unknown) = digital::logic_not(width, logic(bus)?);
            (value, Some(unknown))
        }
        Builtin::BitNot => {
            let [bus] = operands(values)?;
            (digital::not(width, plane(bus)?), None)
        }
        Builtin::BitAnd => gate(width, is_logic, values, digital::and, digital::logic_and)?,
        Builtin::BitOr => gate(width, is_logic, values, digital::or, digital::logic_or)?,
        Builtin::BitXor => gate(width, is_logic, values, digital::xor, digital::logic_xor)?,
        Builtin::Min
        | Builtin::Max
        | Builtin::MinOf
        | Builtin::MaxOf
        | Builtin::Abs
        | Builtin::Clamp
        | Builtin::Sqrt
        | Builtin::Near
        | Builtin::Sum
        | Builtin::DecimalDiv
        | Builtin::Quantize
        | Builtin::Quantity(_)
        | Builtin::Magnitude(_)
        | Builtin::IsSome
        | Builtin::Some
        | Builtin::Unwrap
        | Builtin::Length
        | Builtin::Get
        | Builtin::Contains
        | Builtin::Entries
        | Builtin::StartsWith
        | Builtin::EndsWith
        | Builtin::ContainsIgnoreAsciiCase
        | Builtin::StartsWithIgnoreAsciiCase
        | Builtin::EndsWithIgnoreAsciiCase
        | Builtin::Substring
        | Builtin::ExactCast
        | Builtin::RoundedCast
        | Builtin::CaseEqual => return Err(Error::invariant("not a bus builtin")),
    };
    Ok(ExpressionValue(match unknown {
        Some(unknown) => Repr::Logic4 {
            width,
            value: value.into(),
            unknown: unknown.into(),
        },
        None => Repr::Bits {
            width,
            limbs: value.into(),
        },
    }))
}
