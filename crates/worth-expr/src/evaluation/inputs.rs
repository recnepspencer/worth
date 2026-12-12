//! Sealed, immutable operand snapshots.
//!
//! Inputs bind values to a schema's declared operands before evaluation
//! starts. Evaluation reads only what was bound: there is no callback that
//! could do arbitrary work or I/O.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::error::{Detail, Error, ExpressionResult};
use crate::types::{ExpressionSchema, ExpressionType, IntegerType};
use crate::width::u32_to_usize;

use super::value::{ExpressionValue, Repr};

/// Most formulas bind at most two operands. Keep those inline, and
/// store any further bindings sparsely even for very large schemas.
#[derive(Debug, Default)]
struct Bindings {
    first: [Option<(usize, ExpressionValue)>; 2],
    rest: BTreeMap<usize, ExpressionValue>,
}

impl Bindings {
    fn get(&self, index: &usize) -> Option<&ExpressionValue> {
        self.first
            .iter()
            .flatten()
            .find(|(i, _)| i == index)
            .map(|(_, value)| value)
            .or_else(|| self.rest.get(index))
    }

    fn insert(&mut self, index: usize, value: ExpressionValue) {
        if let Some(slot) = self.first.iter_mut().find(|slot| slot.is_none()) {
            *slot = Some((index, value));
        } else {
            self.rest.insert(index, value);
        }
    }
}

/// Operand values bound against one schema.
#[derive(Debug, Clone)]
pub struct ExpressionInputs {
    schema: ExpressionSchema,
    values: Arc<Bindings>,
}

impl ExpressionInputs {
    pub fn builder(schema: &ExpressionSchema) -> ExpressionInputsBuilder {
        ExpressionInputsBuilder {
            schema: schema.clone(),
            values: Bindings::default(),
        }
    }

    pub fn schema(&self) -> &ExpressionSchema {
        &self.schema
    }

    pub(super) fn checked(
        &self,
        name: &str,
        ty: &ExpressionType,
    ) -> ExpressionResult<Option<&ExpressionValue>> {
        let Some(index) = self.schema.operand_index(name) else {
            return Ok(None);
        };
        if let Some((_, declared)) = self.schema.operand_at(index)
            && declared != ty
        {
            return Err(Error::new(Detail::TypeMismatch {
                expected: ty.to_string(),
                found: declared.to_string(),
            }));
        }
        Ok(self.values.get(&index))
    }

    /// The value bound to operand `name`, if any.
    pub fn value(&self, name: &str) -> Option<&ExpressionValue> {
        self.values.get(&self.schema.operand_index(name)?)
    }
}

/// Binds operand values one at a time, checking each against its declared
/// type.
#[derive(Debug)]
pub struct ExpressionInputsBuilder {
    schema: ExpressionSchema,
    values: Bindings,
}

impl ExpressionInputsBuilder {
    /// Binds `value` to operand `name`. Unknown and repeated operands deny,
    /// as does a value that does not conform to the declared type.
    pub fn bind(mut self, name: &str, value: ExpressionValue) -> ExpressionResult<Self> {
        let Some(index) = self.schema.operand_index(name) else {
            return Err(Error::new(Detail::UnknownBinding(name.to_string())));
        };
        if self.values.get(&index).is_some() {
            return Err(Error::new(Detail::AmbiguousBinding(name.to_string())));
        }
        let (_, ty) = self
            .schema
            .operand_at(index)
            .ok_or_else(|| Error::invariant("the operand index belongs to the schema"))?;
        conform(&self.schema, &value, ty)?;
        self.values.insert(index, value);
        Ok(self)
    }

    /// Operands left unbound deny with `MissingOperand` only if evaluation
    /// reads them.
    pub fn build(self) -> ExpressionInputs {
        ExpressionInputs {
            schema: self.schema,
            values: Arc::new(self.values),
        }
    }
}

/// The value's shape, for mismatch details.
fn shape(value: &ExpressionValue) -> &'static str {
    match &value.0 {
        Repr::Bool(_) => "Bool",
        Repr::Integer(_) => "integer",
        Repr::Float32(_) => "Float32",
        Repr::Float64(_) => "Float64",
        Repr::Decimal(_) => "Decimal",
        Repr::String(_) => "String",
        Repr::Bytes(_) => "Bytes",
        Repr::Id(_) => "ID",
        Repr::Enum(_) => "enum variant",
        Repr::Quantity(_) => "quantity",
        Repr::Bits { .. } => "Bits",
        Repr::Logic4 { .. } => "Logic4",
        Repr::None | Repr::Some(_) => "option",
        Repr::List(_) => "list",
        Repr::Map(_) => "map",
        Repr::Record(_) => "record",
        Repr::Entry(_) => "map entry",
        Repr::Date(_) => "Date",
    }
}

/// Checks `value` against `ty` with an explicit worklist, so nesting depth
/// never becomes native recursion.
fn conform(
    schema: &ExpressionSchema,
    value: &ExpressionValue,
    ty: &ExpressionType,
) -> ExpressionResult<()> {
    let mut pending = Vec::new();
    let mut first = Some((value, ty));
    while let Some((value, ty)) = first.take().or_else(|| pending.pop()) {
        let fits = match (&value.0, ty) {
            (Repr::Bool(_), ExpressionType::Bool)
            | (Repr::Float32(_), ExpressionType::Float32)
            | (Repr::Float64(_), ExpressionType::Float64)
            | (Repr::Decimal(_), ExpressionType::Decimal)
            | (Repr::String(_), ExpressionType::String)
            | (Repr::Bytes(_), ExpressionType::Bytes)
            | (Repr::Id(_), ExpressionType::Id(_))
            | (Repr::Quantity(_), ExpressionType::Quantity(_))
            | (Repr::Date(_), ExpressionType::Date)
            | (Repr::None, ExpressionType::Option(_)) => true,
            (Repr::Integer(integer), ExpressionType::Integer(width)) => {
                if !(IntegerType::min(*width)..=IntegerType::max(*width)).contains(integer) {
                    return Err(Error::new(Detail::InvalidValue(
                        "an integer operand exceeds its declared width",
                    )));
                }
                true
            }
            (Repr::Bits { width, .. }, ExpressionType::Bits(declared))
            | (Repr::Logic4 { width, .. }, ExpressionType::Logic4(declared)) => width == declared,
            (Repr::Enum(index), ExpressionType::Enum(name)) => schema
                .variant_count(name)
                .is_some_and(|count| u32_to_usize(*index) < count),
            (Repr::Some(inner), ExpressionType::Option(inner_ty)) => {
                pending.push((inner, &**inner_ty));
                true
            }
            (Repr::List(parts), ExpressionType::List(element)) => {
                pending.extend(parts.items.iter().map(|item| (item, &**element)));
                true
            }
            (Repr::Map(parts), ExpressionType::Map(key, entry))
            | (Repr::Entry(parts), ExpressionType::MapEntry(key, entry)) => {
                for pair in parts.items.as_chunks::<2>().0 {
                    pending.push((&pair[0], &**key));
                    pending.push((&pair[1], &**entry));
                }
                true
            }
            (Repr::Record(parts), ExpressionType::Record(name)) => {
                match schema.record(name.name()) {
                    Some(declaration)
                        if declaration.name() == name
                            && declaration.fields().len() == parts.items.len() =>
                    {
                        let fields = declaration.fields().map(|(_, field)| field);
                        pending.extend(parts.items.iter().zip(fields));
                        true
                    }
                    _ => false,
                }
            }
            _ => false,
        };
        if !fits {
            return Err(Error::new(Detail::TypeMismatch {
                expected: ty.to_string(),
                found: shape(value).to_string(),
            }));
        }
    }
    Ok(())
}
