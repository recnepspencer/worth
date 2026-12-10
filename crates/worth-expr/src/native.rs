//! Lossless correspondence between stored values and expression operands.

use std::sync::Arc;

use worth_value::{Value, ValueKind};

use crate::error::{Detail, Error};
use crate::types::{ExpressionType, IntegerType};
use crate::ExpressionValue;

fn unsupported() -> Error {
    Error::new(Detail::InvalidValue(
        "this stored value kind has no lossless expression correspondence",
    ))
}

impl ExpressionType {
    /// The exact expression type of a stored scalar kind. Identities, names,
    /// blobs, secrets, stamps and timestamps need their own contract.
    pub fn from_value_kind(kind: ValueKind) -> Result<Self, Error> {
        Ok(match kind {
            ValueKind::Bool => Self::Bool,
            ValueKind::Int => Self::Integer(IntegerType::Int64),
            ValueKind::UInt => Self::Integer(IntegerType::UInt64),
            ValueKind::Float => Self::Float64,
            ValueKind::Decimal => Self::Decimal,
            ValueKind::Text => Self::String,
            ValueKind::Bytes => Self::Bytes,
            ValueKind::Date => Self::Date,
            ValueKind::BigInt
            | ValueKind::Timestamp
            | ValueKind::Entity
            | ValueKind::Name
            | ValueKind::Blob
            | ValueKind::Secret
            | ValueKind::Stamp => return Err(unsupported()),
        })
    }
}

impl ExpressionValue {
    /// Interprets a stored scalar of a kind [`ExpressionType::from_value_kind`]
    /// accepts. Non-finite floats deny, since expression floats are finite.
    pub fn from_value(value: &Value) -> Result<Self, Error> {
        Ok(match value {
            Value::Bool(value) => Self::bool(*value),
            Value::Int(value) => Self::integer(i128::from(*value)),
            Value::UInt(value) => Self::integer(i128::from(*value)),
            Value::Float(value) => return Self::float64(*value),
            Value::Decimal(value) => Self::decimal(**value),
            Value::Text(value) => Self::string(Arc::clone(value)),
            Value::Bytes(value) => Self::bytes(value.as_bytes()),
            Value::Date(value) => Self::date(*value),
            Value::BigInt(_)
            | Value::Timestamp(_)
            | Value::Entity(_)
            | Value::Name(_)
            | Value::Blob(_)
            | Value::Secret(_)
            | Value::Stamp(_) => return Err(unsupported()),
        })
    }
}
