use super::{Json, Scalar, WorthAction, WorthRow};
use crate::{entity_id::decode_id, Error};
use std::sync::Arc;
use worth_query_decl::lowering::FieldDecl;
use worth_query_decl::lowering::{Value, ValueKind};
use worth_query_decl::{CanonicalF64, Decimal, Timestamp};

/// The declared JSON output of an installed action. Derive WorthOutput on records.
// v2-guard: law-trait
pub trait WireOutput: serde::Serialize {
    const FIELDS: &'static [FieldDecl] = &[];
    const SCALAR: Option<FieldDecl> = None;
}
impl WireOutput for () {}
macro_rules! scalar_outputs {
    ($($ty:ty),*) => {$(
        impl WireOutput for $ty {
            const SCALAR: Option<FieldDecl> = Some(FieldDecl::of::<$ty>("result"));
        }
    )*}
}
scalar_outputs!(bool, i32, u32, i64, u64);

type Fields = Vec<(&'static str, Scalar)>;

#[derive(Debug)]
pub(crate) struct ActionShape {
    pub(crate) input: Fields,
    pub(crate) optional: Vec<&'static str>,
    pub(crate) output: Fields,
    pub(crate) scalar: Option<Scalar>,
    pub(crate) reviewed: bool,
    pub(crate) fresh: bool,
    pub(crate) quorum: bool,
}

impl ActionShape {
    pub(crate) fn of<A: WorthAction + WorthRow, O: WireOutput>() -> Result<Self, Error> {
        let record = |fields: &'static [FieldDecl]| {
            fields
                .iter()
                .map(|f| Ok((f.wire_name(), Scalar::of_field(f).ok_or(Error::Encoding)?)))
                .collect::<Result<_, Error>>()
        };
        Ok(Self {
            input: record(A::FIELDS)?,
            optional: A::FIELDS
                .iter()
                .filter(|f| f.shape().is_optional())
                .map(FieldDecl::wire_name)
                .collect(),
            output: record(O::FIELDS)?,
            scalar: O::SCALAR.as_ref().and_then(Scalar::of_field),
            reviewed: A::ACTION.is_reviewed(),
            fresh: A::ACTION.fresh_auth_policy().is_some(),
            quorum: A::ACTION.approval_rule().is_some(),
        })
    }

    /// Validate the serialized result before the write can publish. Move each
    /// value once so a wire rename cannot overwrite another Rust field.
    pub(crate) fn encode<O: WireOutput>(&self, output: &O) -> Result<Json, Error> {
        let value = serde_json::to_value(output).map_err(|_| Error::Encoding)?;
        if let Some(scalar) = self.scalar {
            return valid(scalar, &value)
                .then_some(value)
                .ok_or(Error::Encoding);
        }
        if self.output.is_empty() {
            return value.is_null().then_some(value).ok_or(Error::Encoding);
        }
        let Json::Object(mut fields) = value else {
            return Err(Error::Encoding);
        };
        if fields.len() != self.output.len() {
            return Err(Error::Encoding);
        }
        let mut result = serde_json::Map::new();
        for (decl, &(key, kind)) in O::FIELDS.iter().zip(&self.output) {
            let field = fields.remove(decl.name()).ok_or(Error::Encoding)?;
            if !valid(kind, &field) || result.insert(key.to_owned(), field).is_some() {
                return Err(Error::Encoding);
            }
        }
        Ok(Json::Object(result))
    }
}
fn valid(scalar: Scalar, field: &Json) -> bool {
    match scalar {
        Scalar::Bool => field.is_boolean(),
        Scalar::Text | Scalar::Decimal | Scalar::Entity => field.is_string(),
        Scalar::I32 => field
            .as_i64()
            .is_some_and(|number| i32::try_from(number).is_ok()),
        Scalar::U32 => field
            .as_u64()
            .is_some_and(|number| u32::try_from(number).is_ok()),
        Scalar::Signed | Scalar::Timestamp => field.is_i64(),
        Scalar::Unsigned => field.is_u64(),
    }
}

/// Decode a JSON request body directly into a declared `WorthAction` using
/// `A::FIELDS` and `A::from_slots`, strictly rejecting unknown keys.
pub(crate) fn decode_action<A: WorthAction + WorthRow>(json: &Json) -> Result<A, Error> {
    let fields = A::FIELDS;
    let object = match json {
        Json::Object(map) => Some(map),
        Json::Null if fields.is_empty() => None,
        Json::Null | Json::Bool(_) | Json::Number(_) | Json::String(_) | Json::Array(_) => {
            return Err(Error::Invalid);
        }
    };
    if let Some(map) = object {
        for key in map.keys() {
            if !fields.iter().any(|decl| decl.wire_name() == key.as_str()) {
                return Err(Error::Invalid);
            }
        }
    }
    let mut slots = Vec::with_capacity(fields.len());
    for decl in fields {
        let raw = object.and_then(|map| map.get(decl.wire_name()));
        match raw {
            None | Some(Json::Null) if decl.shape().is_optional() => slots.push(None),
            None | Some(Json::Null) => return Err(Error::Invalid),
            Some(value) => slots.push(Some(decode_field_value(decl.shape().kind(), value)?)),
        }
    }
    A::from_slots(&slots).map_err(|_| Error::Invalid)
}

pub(crate) fn decode_field_value(kind: ValueKind, value: &Json) -> Result<Value, Error> {
    match kind {
        ValueKind::Bool => value.as_bool().map(Value::Bool).ok_or(Error::Invalid),
        ValueKind::Int => value.as_i64().map(Value::Int).ok_or(Error::Invalid),
        ValueKind::UInt => value.as_u64().map(Value::UInt).ok_or(Error::Invalid),
        ValueKind::Float => value
            .as_f64()
            .and_then(|f| CanonicalF64::from_f64(f).ok())
            .map(Value::Float)
            .ok_or(Error::Invalid),
        ValueKind::Text => value
            .as_str()
            .map(|s| Value::Text(Arc::from(s)))
            .ok_or(Error::Invalid),
        ValueKind::Entity => value
            .as_str()
            .ok_or(Error::Invalid)
            .and_then(|s| decode_id(s).ok_or(Error::Invalid))
            .map(Value::Entity),
        ValueKind::Timestamp => value
            .as_i64()
            .map(|us| Value::Timestamp(Timestamp::from_unix_micros(us)))
            .ok_or(Error::Invalid),
        ValueKind::Decimal => value
            .as_str()
            .and_then(|s| s.parse::<Decimal>().ok())
            .map(|d| Value::Decimal(Arc::new(d)))
            .ok_or(Error::Invalid),
        ValueKind::BigInt
        | ValueKind::Date
        | ValueKind::Bytes
        | ValueKind::Blob
        | ValueKind::Name
        | ValueKind::Stamp
        | ValueKind::Secret => Err(Error::Invalid),
    }
}
