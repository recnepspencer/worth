use super::{Json, Scalar, WorthAction, WorthRow};
use crate::{entity_id::decode_id, Error};
use std::sync::Arc;
use worth_query_decl::lowering::FieldDecl;
use worth_query_decl::lowering::{Value, ValueKind};
use worth_query_decl::{CanonicalF64, Decimal, Timestamp};

/// A result member is always present, even when its value can be null.
/// Results have no stored row layout or storage bound on response text.
#[doc(hidden)]
pub struct OutputField {
    name: &'static str,
    wire: &'static str,
    nullable: bool,
    scalar: fn() -> Option<Scalar>,
}

impl OutputField {
    pub const fn of<T: worth_query_decl::lowering::StoredField>(
        name: &'static str,
        nullable: bool,
    ) -> Self {
        Self {
            name,
            wire: name,
            nullable: nullable || T::SHAPE.is_optional(),
            scalar: || Scalar::of_field(&FieldDecl::of::<T>("result")),
        }
    }

    pub const fn text(name: &'static str, nullable: bool) -> Self {
        Self {
            name,
            wire: name,
            nullable,
            scalar: || Some(Scalar::Text),
        }
    }

    pub const fn wire(mut self, name: &'static str) -> Self {
        self.wire = name;
        self
    }
}

/// The declared JSON output of an installed action. Derive WorthOutput on records.
// v2-guard: law-trait
pub trait WireOutput: Sized {
    const ENCODE: fn(&Self) -> Result<Json, Error>;
    const FIELDS: &'static [OutputField] = &[];
    const SCALAR: Option<FieldDecl> = None;
}
#[doc(hidden)]
pub fn serialize_output<O: serde::Serialize>(output: &O) -> Result<Json, Error> {
    serde_json::to_value(output).map_err(|_| Error::Encoding)
}
impl WireOutput for () {
    const ENCODE: fn(&Self) -> Result<Json, Error> = serialize_output;
}
impl<E: worth_query_decl::lowering::WorthEntity> WireOutput for worth_query_decl::EntityRef<E> {
    const ENCODE: fn(&Self) -> Result<Json, Error> =
        |row| Ok(Json::String(crate::entity_id::id(row.id())));
    const SCALAR: Option<FieldDecl> = Some(FieldDecl::of::<Self>("result"));
}
macro_rules! scalar_outputs {
    ($($ty:ty),*) => {$(
        impl WireOutput for $ty {
            const ENCODE:fn(&Self)->Result<Json,Error>=serialize_output;
            const SCALAR: Option<FieldDecl> = Some(FieldDecl::of::<$ty>("result"));
        }
    )*}
}
scalar_outputs!(bool, i8, u8, i16, u16, i32, u32, i64, u64);

type Fields = Vec<(&'static str, Scalar)>;

#[derive(Debug)]
pub(crate) struct ActionShape {
    pub(crate) input: Fields,
    pub(crate) optional: Vec<&'static str>,
    pub(crate) output: Fields,
    pub(crate) nullable: Vec<&'static str>,
    pub(crate) scalar: Option<Scalar>,
    pub(crate) reviewed: bool,
    pub(crate) fresh: bool,
    pub(crate) quorum: bool,
    pub(crate) review: Fields,
    pub(crate) review_nullable: Vec<&'static str>,
}

impl ActionShape {
    pub(crate) fn of<A: WorthAction + WorthRow, O: WireOutput>() -> Result<Self, Error> {
        Ok(Self {
            input: A::FIELDS
                .iter()
                .map(|f| Ok((f.wire_name(), Scalar::of_field(f).ok_or(Error::Encoding)?)))
                .collect::<Result<_, Error>>()?,
            optional: A::FIELDS
                .iter()
                .filter(|f| f.shape().is_optional())
                .map(FieldDecl::wire_name)
                .collect(),
            output: O::FIELDS
                .iter()
                .map(|f| Ok((f.wire, (f.scalar)().ok_or(Error::Encoding)?)))
                .collect::<Result<_, Error>>()?,
            nullable: O::FIELDS
                .iter()
                .filter(|f| f.nullable)
                .map(|f| f.wire)
                .collect(),
            scalar: O::SCALAR.as_ref().and_then(Scalar::of_field),
            reviewed: A::ACTION.is_reviewed(),
            fresh: A::ACTION.fresh_auth_policy().is_some(),
            quorum: A::ACTION.reviewing().is_some(),
            review: A::ACTION
                .review_fields()
                .iter()
                .filter(|f| disclosed(f))
                .map(|f| Ok((f.wire_name(), Scalar::of_field(f).ok_or(Error::Encoding)?)))
                .collect::<Result<_, Error>>()?,
            review_nullable: A::ACTION
                .review_fields()
                .iter()
                .filter(|f| disclosed(f))
                .filter(|f| f.shape().is_optional())
                .map(FieldDecl::wire_name)
                .collect(),
        })
    }

    /// Validate the serialized result before the write can publish. Move each
    /// value once so a wire rename cannot overwrite another Rust field.
    pub(crate) fn encode<O: WireOutput>(&self, output: &O) -> Result<Json, Error> {
        let value = (O::ENCODE)(output)?;
        if let Some(scalar) = self.scalar {
            return valid(scalar, &value, false)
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
            let field = fields.remove(decl.name).ok_or(Error::Encoding)?;
            if !valid(kind, &field, decl.nullable) || result.insert(key.to_owned(), field).is_some()
            {
                return Err(Error::Encoding);
            }
        }
        Ok(Json::Object(result))
    }
}
fn valid(scalar: Scalar, field: &Json, nullable: bool) -> bool {
    if field.is_null() {
        return nullable;
    }
    match scalar {
        Scalar::Bool => field.is_boolean(),
        Scalar::Text | Scalar::Decimal | Scalar::Entity => field.is_string(),
        Scalar::I8 => field.as_i64().is_some_and(|v| i8::try_from(v).is_ok()),
        Scalar::U8 => field.as_i64().is_some_and(|v| u8::try_from(v).is_ok()),
        Scalar::I16 => field.as_i64().is_some_and(|v| i16::try_from(v).is_ok()),
        Scalar::U16 => field.as_i64().is_some_and(|v| u16::try_from(v).is_ok()),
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
pub(crate) fn decode_action<A: WorthRow>(json: &Json, name: &'static str) -> Result<A, Error> {
    use crate::InputReason;
    let invalid = |field, reason| Error::InvalidInput {
        action: name,
        field,
        reason,
    };
    let fields = A::FIELDS;
    let object = match json {
        Json::Object(map) => Some(map),
        Json::Null if fields.is_empty() => None,
        Json::Null | Json::Bool(_) | Json::Number(_) | Json::String(_) | Json::Array(_) => {
            return Err(invalid("$", InputReason::Object))
        }
    };
    let mut slots = Vec::with_capacity(fields.len());
    for decl in fields {
        let key = decl.wire_name();
        let scalar = Scalar::of_field(decl).ok_or(Error::Encoding)?;
        let shape = expected(scalar);
        let bad = || invalid(key, InputReason::Expected(shape));
        match object.and_then(|map| map.get(key)) {
            None | Some(Json::Null) if decl.shape().is_optional() => slots.push(None),
            None => return Err(invalid(key, InputReason::Missing(shape))),
            Some(value) if valid(scalar, value, false) => slots.push(Some(
                decode_field_value(decl.shape().kind(), value).map_err(|_| bad())?,
            )),
            Some(_) => return Err(bad()),
        }
    }
    if object.is_some_and(|map| {
        map.keys()
            .any(|k| !fields.iter().any(|d| d.wire_name() == k))
    }) {
        return Err(invalid("$", InputReason::UnknownField));
    }
    A::from_slots(&slots).map_err(|_| {
        if let Some(field) = A::invalid_input(&slots)
            && let Some(scalar) = Scalar::of_field(field)
        {
            return invalid(field.wire_name(), InputReason::Expected(expected(scalar)));
        }
        invalid("$", InputReason::Object)
    })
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

fn expected(scalar: Scalar) -> &'static str {
    match scalar {
        Scalar::Bool => "Send true or false.",
        Scalar::I8 => "Send a signed 8-bit integer.",
        Scalar::U8 => "Send an unsigned 8-bit integer.",
        Scalar::I16 => "Send a signed 16-bit integer.",
        Scalar::U16 => "Send an unsigned 16-bit integer.",
        Scalar::I32 => "Send a signed 32-bit integer.",
        Scalar::U32 => "Send an unsigned 32-bit integer.",
        Scalar::Signed => "Send a signed 64-bit integer.",
        Scalar::Unsigned => "Send an unsigned 64-bit integer.",
        Scalar::Text => "Send a string within the declared text limit.",
        Scalar::Entity => "Send an encoded entity ID for the declared table.",
        Scalar::Decimal => "Send a decimal as a string.",
        Scalar::Timestamp => "Send Unix time in whole microseconds.",
    }
}

pub(super) fn disclosed(field: &FieldDecl) -> bool {
    field.shape().policy() == worth_query_decl::lowering::FieldPolicy::Open
}

pub(crate) fn encode_row<R: WorthRow>(row: R) -> Result<Json, Error> {
    let slots = row.into_slots().map_err(|_| Error::Encoding)?;
    let mut result = serde_json::Map::new();
    for (field, slot) in R::FIELDS.iter().zip(slots).filter(|(f, _)| disclosed(f)) {
        let value = match slot {
            Some(value) => Scalar::of_field(field)
                .ok_or(Error::Encoding)?
                .encode(&value)?,
            None if field.shape().is_optional() => Json::Null,
            None => return Err(Error::Encoding),
        };
        if result.insert(field.wire_name().to_owned(), value).is_some() {
            return Err(Error::Encoding);
        }
    }
    Ok(Json::Object(result))
}
