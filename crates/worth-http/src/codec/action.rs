use super::{ActionCodec, Json, Scalar, WorthAction, WorthRow};
use crate::{entity_id::decode_id, Error};
use std::marker::PhantomData;
use std::sync::Arc;
use worth_query_decl::lowering::{Value, ValueKind};
use worth_query_decl::{CanonicalF64, Decimal, Timestamp};

/// Required scalar fields of the codec's serde record. Selectors check field
/// types at compile time; no sample values or runtime reflection are needed.
pub struct JsonRecord<T>(Fields, PhantomData<fn(&T)>);

type Fields = Vec<(&'static str, Scalar)>;

impl<T> Default for JsonRecord<T> {
    fn default() -> Self {
        Self(Vec::new(), PhantomData)
    }
}

macro_rules! field {
    ($name:ident, $ty:ty, $kind:ident) => {
        pub fn $name(mut self, key: &'static str, _: fn(&T) -> &$ty) -> Self {
            self.0.push((key, Scalar::$kind));
            self
        }
    };
}

impl<T> JsonRecord<T> {
    field!(boolean, bool, Bool);
    field!(text, String, Text);
    field!(i32, i32, I32);
    field!(u32, u32, U32);
    field!(i64, i64, Signed);
    field!(u64, u64, Unsigned);
}

/// Output record descriptor for client contract generation. Input fields are
/// derived automatically from `A: WorthAction + WorthRow` (`A::FIELDS`).
// v2-guard: law-trait
pub trait DescribableActionCodec<A: WorthAction + WorthRow>: ActionCodec<A> {
    fn output() -> JsonRecord<Self::Output>;
}

pub struct JsonAction<A, C: ?Sized>(fn() -> Result<ActionShape, Error>, PhantomData<fn(&C) -> A>);

impl<A: WorthAction + WorthRow, C: DescribableActionCodec<A>> JsonAction<A, C> {
    pub const fn of() -> Self {
        Self(
            || {
                let mut input = Vec::with_capacity(A::FIELDS.len());
                for field in A::FIELDS {
                    if field.shape().is_optional() {
                        return Err(Error::Encoding);
                    }
                    let scalar = Scalar::of_field(field).ok_or(Error::Encoding)?;
                    input.push((field.name(), scalar));
                }
                Ok(ActionShape {
                    input,
                    output: C::output().0,
                })
            },
            PhantomData,
        )
    }
}

#[derive(Debug)]
pub(crate) struct ActionShape {
    pub(crate) input: Fields,
    pub(crate) output: Fields,
}

impl ActionShape {
    pub(crate) fn of<A: WorthAction + WorthRow, C: ActionCodec<A>>() -> Result<Option<Self>, Error>
    {
        C::JSON.map(|descriptor| (descriptor.0)()).transpose()
    }

    pub(crate) fn accepts(fields: &Fields, value: &Json) -> bool {
        let Some(object) = value.as_object() else {
            return false;
        };
        object.len() == fields.len()
            && fields.iter().all(|(key, scalar)| {
                object.get(*key).is_some_and(|field| match scalar {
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
                })
            })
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
            if !fields.iter().any(|decl| decl.name() == key.as_str()) {
                return Err(Error::Invalid);
            }
        }
    }
    let mut slots = Vec::with_capacity(fields.len());
    for decl in fields {
        let raw = object.and_then(|map| map.get(decl.name()));
        match raw {
            None | Some(Json::Null) if decl.shape().is_optional() => slots.push(None),
            None | Some(Json::Null) => return Err(Error::Invalid),
            Some(value) => slots.push(Some(decode_field_value(decl.shape().kind(), value)?)),
        }
    }
    A::from_slots(&slots).map_err(|_| Error::Invalid)
}

fn decode_field_value(kind: ValueKind, value: &Json) -> Result<Value, Error> {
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
