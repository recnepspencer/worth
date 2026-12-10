//! Builtin calls. Option and collection builtins record exactly the part of
//! an operand they inspect, such as its presence, length, one element, or one
//! key. Every other builtin consumes its arguments whole, then computes
//! directly or starts a job whose work depends on their contents.

use super::decimal::{self, Rounding};
use super::text::ByteComparison;
use super::{float, quantity};
use crate::builtins::Builtin;
use crate::error::{Detail, Error, ExpressionResult};
use crate::types::ExpressionType;
use crate::width::usize_to_u64;

use super::apply::take;
use super::buses::bus;
use super::invariant::Established;
use super::jobs::{Clamp, Fold, Job};
use super::machine::{Applied, Held, Machine};
use super::maps::{Entries, Lookup};
use super::numbers::{self, decimal_of, integer_of, magnitude_of};
use super::paths::{ExpressionReadKind, Origin};
use super::scan::TextJob;
use super::value::{ExpressionValue, Repr};

fn rounding(value: &ExpressionValue) -> ExpressionResult<Rounding> {
    let variant = value
        .as_variant()
        .established("admission typed this as Rounding")?;
    Ok(Rounding::from_variant(variant))
}

impl Machine {
    pub(super) fn builtin(
        &mut self,
        builtin: Builtin,
        ty: &ExpressionType,
        types: &[&ExpressionType],
        arguments: Vec<Held>,
    ) -> ExpressionResult<Applied> {
        let over_map = matches!(types.first(), Some(ExpressionType::Map(..)));
        let over_list = matches!(types.first(), Some(ExpressionType::List(_)));
        let job = match builtin {
            Builtin::Some => return self.wrap(arguments),
            Builtin::IsSome | Builtin::Unwrap => {
                return self.presence(arguments, builtin == Builtin::Unwrap);
            }
            Builtin::Length => return self.length(arguments),
            Builtin::Get | Builtin::Contains if over_map => {
                let [map, key] = take(arguments)?;
                self.runtime.consume(&key)?;
                Lookup::job(map, key.value, builtin == Builtin::Get)
            }
            Builtin::Get => return self.element(arguments),
            Builtin::Entries => {
                let [map] = take(arguments)?;
                self.runtime.read(&map, ExpressionReadKind::Length)?;
                Entries::job(map)
            }
            Builtin::Contains => {
                let [collection, probe] = self.strict(arguments)?;
                if over_list {
                    Fold::member(&collection, probe)
                } else {
                    let meter = &mut self.runtime.meter;
                    TextJob::contains(collection, probe, ByteComparison::Exact, meter)?
                }
            }
            Builtin::Min | Builtin::Max => {
                let [a, b] = self.strict(arguments)?;
                Job::pick(builtin == Builtin::Max, a, b)
            }
            Builtin::MinOf | Builtin::MaxOf => {
                let [list] = self.strict(arguments)?;
                Fold::extreme(builtin == Builtin::MaxOf, &list)
            }
            Builtin::Sum => {
                let [list] = self.strict(arguments)?;
                Fold::sum(ty, &list)?
            }
            Builtin::Clamp => Clamp::job(self.strict(arguments)?),
            Builtin::ContainsIgnoreAsciiCase => {
                let [text, needle] = self.strict(arguments)?;
                let meter = &mut self.runtime.meter;
                TextJob::contains(text, needle, ByteComparison::IgnoreAsciiCase, meter)?
            }
            Builtin::StartsWith | Builtin::EndsWith => {
                let [text, affix] = self.strict(arguments)?;
                let suffix = builtin == Builtin::EndsWith;
                TextJob::affix(text, affix, suffix, ByteComparison::Exact)
            }
            Builtin::StartsWithIgnoreAsciiCase | Builtin::EndsWithIgnoreAsciiCase => {
                let [text, affix] = self.strict(arguments)?;
                let suffix = builtin == Builtin::EndsWithIgnoreAsciiCase;
                TextJob::affix(text, affix, suffix, ByteComparison::IgnoreAsciiCase)
            }
            Builtin::Substring => {
                let [text, low, high] = self.strict(arguments)?;
                match substring(text, integer_of(&low)?, integer_of(&high)?) {
                    Some(job) => job,
                    None => return ready(ExpressionValue::none()),
                }
            }
            Builtin::Abs => {
                let [value] = self.strict(arguments)?;
                return ready(numbers::abs(ty, &value)?);
            }
            Builtin::Sqrt => {
                let [value] = self.strict(arguments)?;
                return ready(numbers::sqrt(ty, &value)?);
            }
            Builtin::Near => return ready(near(self.strict(arguments)?)?),
            Builtin::DecimalDiv => {
                let [a, b, scale, mode] = self.strict(arguments)?;
                let (a, b, scale) = (decimal_of(&a)?, decimal_of(&b)?, integer_of(&scale)?);
                let quotient = decimal::divide(a, b, scale, rounding(&mode)?)?;
                return ready(numbers::decimal_value(quotient));
            }
            Builtin::Quantize => {
                let [value, scale, mode] = self.strict(arguments)?;
                let (value, scale) = (decimal_of(&value)?, integer_of(&scale)?);
                let quantized = decimal::quantize(value, scale, rounding(&mode)?)?;
                return ready(numbers::decimal_value(quantized));
            }
            Builtin::Quantity(unit) => {
                let [value] = self.strict(arguments)?;
                let canonical = quantity::to_canonical(magnitude_of(&value)?, unit)?;
                return ready(numbers::quantity(canonical));
            }
            Builtin::Magnitude(unit) => {
                let [value] = self.strict(arguments)?;
                let magnitude = quantity::in_unit(magnitude_of(&value)?, unit)?;
                return ready(numbers::float64(magnitude));
            }
            Builtin::ExactCast | Builtin::RoundedCast => {
                let [value] = self.strict(arguments)?;
                return ready(numbers::cast(builtin, ty, &value)?);
            }
            Builtin::Truncate
            | Builtin::Extend
            | Builtin::ToBits
            | Builtin::BitSlice { .. }
            | Builtin::BitAnd
            | Builtin::BitOr
            | Builtin::BitXor
            | Builtin::BitNot
            | Builtin::ShiftLeft
            | Builtin::ShiftRight
            | Builtin::Concat
            | Builtin::BitsAdd
            | Builtin::WrappingAdd
            | Builtin::LogicEq
            | Builtin::CaseEqual
            | Builtin::Mux => {
                let values = self.consume_all(arguments)?;
                return ready(bus(builtin, ty, &values, &mut self.runtime.meter)?);
            }
        };
        Ok(Applied::Job(job))
    }

    /// Consumes every argument whole: the strict builtins' operand use.
    fn consume_all(&mut self, arguments: Vec<Held>) -> ExpressionResult<Vec<ExpressionValue>> {
        for held in &arguments {
            self.runtime.consume(held)?;
        }
        Ok(arguments.into_iter().map(|held| held.value).collect())
    }

    /// The `N` arguments admission fixed, each consumed whole.
    fn strict<const N: usize>(
        &mut self,
        arguments: Vec<Held>,
    ) -> ExpressionResult<[ExpressionValue; N]> {
        self.consume_all(arguments)?
            .try_into()
            .ok()
            .established("admission fixes each builtin's arity")
    }

    /// `some(value)`: the result keeps its part's origin.
    fn wrap(&mut self, arguments: Vec<Held>) -> ExpressionResult<Applied> {
        let [inner] = take(arguments)?;
        self.runtime.meter.allocate(16)?;
        let value = ExpressionValue::some(inner.value);
        let origin = self.runtime.recorder.parts(vec![inner.origin])?;
        Ok(Applied::Ready(Held { value, origin }))
    }

    /// `is_some` or `unwrap`: reads only the option's presence.
    fn presence(&mut self, arguments: Vec<Held>, unwrap: bool) -> ExpressionResult<Applied> {
        let [option] = take(arguments)?;
        self.runtime.read(&option, ExpressionReadKind::Presence)?;
        let inner = option.value.as_option().flatten();
        if !unwrap {
            return ready(ExpressionValue::bool(inner.is_some()));
        }
        let inner = inner.ok_or_else(|| Error::new(Detail::AbsentValue))?;
        let origin = match &option.origin {
            Origin::Parts(parts) => parts.part(0)?,
            Origin::Computed | Origin::Path(_) => option.origin.clone(),
        };
        let value = inner.clone();
        Ok(Applied::Ready(Held { value, origin }))
    }

    /// `length`: scalars of a String, a read of a collection's length, or a
    /// bus's static width.
    fn length(&mut self, arguments: Vec<Held>) -> ExpressionResult<Applied> {
        let [value] = take(arguments)?;
        let count = |items: usize| i128::from(usize_to_u64(items));
        let length = match &value.value.0 {
            Repr::String(_) => {
                self.runtime.consume(&value)?;
                return Ok(Applied::Job(TextJob::count(value.value)));
            }
            Repr::Bits { width, .. } | Repr::Logic4 { width, .. } => {
                return ready(ExpressionValue::integer(i128::from(*width)));
            }
            Repr::Bytes(bytes) => count(bytes.len()),
            Repr::List(parts) => count(parts.items.len()),
            Repr::Map(parts) => count(parts.items.len()) / 2,
            Repr::Bool(_)
            | Repr::Integer(_)
            | Repr::Float32(_)
            | Repr::Float64(_)
            | Repr::Decimal { .. }
            | Repr::Id(_)
            | Repr::Enum(_)
            | Repr::Quantity(_)
            | Repr::None
            | Repr::Some(_)
            | Repr::Record(_)
            | Repr::Entry(_)
            | Repr::Date(_) => {
                return Err(Error::invariant(
                    "admission measures only text, collections, and buses",
                ));
            }
        };
        self.runtime.read(&value, ExpressionReadKind::Length)?;
        ready(ExpressionValue::integer(length))
    }

    /// List `get`: an in-range index reads a prefix long enough to hold the
    /// element, an index past the end reads the length, and a negative index
    /// reads nothing.
    fn element(&mut self, arguments: Vec<Held>) -> ExpressionResult<Applied> {
        let [list, index] = take(arguments)?;
        self.runtime.consume(&index)?;
        let index = integer_of(&index.value)?;
        let items = list
            .value
            .items()
            .established("admission gets elements of lists")?;
        let Ok(position) = usize::try_from(index) else {
            return ready(ExpressionValue::none());
        };
        let Some(item) = items.get(position) else {
            self.runtime.read(&list, ExpressionReadKind::Length)?;
            return ready(ExpressionValue::none());
        };
        let prefix = ExpressionReadKind::Prefix(usize_to_u64(position) + 1);
        self.runtime.read(&list, prefix)?;
        let meter = &mut self.runtime.meter;
        meter.visit(1)?;
        meter.read();
        let origin = match &list.origin {
            Origin::Path(path) => {
                let element = usize_to_u64(position);
                Origin::Path(self.runtime.recorder.element(*path, element, meter)?)
            }
            Origin::Parts(parts) => parts.part(position)?,
            Origin::Computed => Origin::Computed,
        };
        meter.allocate(16)?;
        let value = ExpressionValue::some(item.clone());
        let origin = self.runtime.recorder.parts(vec![origin])?;
        Ok(Applied::Ready(Held { value, origin }))
    }
}

/// `substring(text, low, high)`: a scalar-range scan over a String, or a
/// bounds-checked copy of Bytes; `None` when no slice can be selected.
fn substring(text: ExpressionValue, low: i128, high: i128) -> Option<Job> {
    if matches!(text.0, Repr::String(_)) {
        return TextJob::range(text, low, high);
    }
    let length = text.as_bytes().map_or(0, <[u8]>::len);
    let (low, high) = (usize::try_from(low).ok()?, usize::try_from(high).ok()?);
    (low <= high && high <= length).then(|| TextJob::copy(text, low, high))
}

/// `near(a, b, absolute, relative)`.
fn near([a, b, absolute, relative]: [ExpressionValue; 4]) -> ExpressionResult<ExpressionValue> {
    let relative = relative
        .as_f64()
        .established("admission typed this as Float64")?;
    let near = float::near(
        magnitude_of(&a)?,
        magnitude_of(&b)?,
        magnitude_of(&absolute)?,
        relative,
    )?;
    Ok(ExpressionValue::bool(near))
}

fn ready(value: ExpressionValue) -> ExpressionResult<Applied> {
    Ok(Applied::Ready(Held::computed(value)))
}
