mod action;
use crate::{entity_id::id, framing::Head, Error};
pub(crate) use action::ActionShape;
pub use action::{DescribableActionCodec, JsonAction, JsonRecord};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value as Json};
use std::collections::BTreeMap;
use worth_query_decl::lowering::{FieldType, Value, ValueKind, WorthAction, WorthQuery, WorthRow};
use worth_query_decl::{lowering::DisclosedField, lowering::FieldDecl, EntityId};
use worth_query_host::{
    Aggregate, DisclosedEntity, Frame, GroupDelta, Live, LiveGroup, QueryPage, RowDelta,
};

/// A parameterless GET using the built-in scalar encoder. The same typed
/// constructor supplies the live query and opts its codec into generation.
// v2-guard: law-trait
pub trait DescribableCodec<Q: WorthQuery>: QueryCodec<Q> {
    fn query() -> Q;
}

pub struct JsonPage<Q>(fn() -> Q);

impl<Q: WorthQuery> JsonPage<Q> {
    pub const fn of<C: DescribableCodec<Q>>() -> Self {
        Self(C::query)
    }

    fn decode(self, params: &Json) -> Result<Q, Error> {
        if params.is_null() {
            Ok((self.0)())
        } else {
            Err(Error::Invalid)
        }
    }
}

/// Custom codecs serve normally. Setting PAGE selects the canonical wire
/// format for this mount, including the null parameter.
// v2-guard: law-trait
pub trait QueryCodec<Q: WorthQuery>: 'static {
    const PAGE: Option<JsonPage<Q>> = None;

    fn decode(params: &Json) -> Result<Q, Error> {
        Self::PAGE.ok_or(Error::Invalid)?.decode(params)
    }

    fn value(value: &Value) -> Result<Json, Error> {
        Scalar::of(value.kind())
            .ok_or(Error::Encoding)?
            .encode(value)
    }
}

pub(crate) fn decode<Q: WorthQuery, C: QueryCodec<Q>>(params: &Json) -> Result<Q, Error> {
    match C::PAGE {
        Some(page) => page.decode(params),
        None => C::decode(params),
    }
}

/// The one JSON value a request target carries as base64url `?params=`,
/// the same value a Subscribe frame carries. Null when there is none.
pub struct QueryParams(pub(crate) Json);

impl QueryParams {
    pub(crate) fn of(head: &Head) -> Result<Self, Error> {
        Self::parse(head.query_param("params")?)
    }

    pub(crate) fn parse(text: Option<String>) -> Result<Self, Error> {
        use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
        let Some(text) = text else {
            return Ok(Self(Json::Null));
        };
        let bytes = URL_SAFE_NO_PAD.decode(text).map_err(|_| Error::Invalid)?;
        serde_json::from_slice(&bytes)
            .map(Self)
            .map_err(|_| Error::Invalid)
    }

    /// The parameters as the route's own serde type.
    pub fn decode<T: DeserializeOwned>(&self) -> Result<T, Error> {
        T::deserialize(&self.0).map_err(|_| Error::Invalid)
    }
}

/// The JSON representation, including the range of each integer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Scalar {
    Bool,
    I32,
    U32,
    Signed,
    Unsigned,
    Text,
    Entity,
    Decimal,
    Timestamp,
}

impl Scalar {
    pub(crate) fn of_field(decl: &FieldDecl) -> Option<Self> {
        use worth_query_decl::WorthBinaryValue;
        let id = decl.identity().identity_tag();
        if id == i32::FINGERPRINT.identity_tag() {
            return Some(Self::I32);
        }
        if id == u32::FINGERPRINT.identity_tag() {
            return Some(Self::U32);
        }
        Self::of(decl.shape().kind())
    }

    fn of(kind: ValueKind) -> Option<Self> {
        use ValueKind as K;
        Some(match kind {
            K::Bool => Self::Bool,
            K::Int => Self::Signed,
            K::UInt => Self::Unsigned,
            K::Text => Self::Text,
            K::Entity => Self::Entity,
            K::Timestamp => Self::Timestamp,
            K::Decimal => Self::Decimal,
            K::BigInt
            | K::Float
            | K::Date
            | K::Bytes
            | K::Blob
            | K::Name
            | K::Stamp
            | K::Secret => return None,
        })
    }

    fn encode(self, value: &Value) -> Result<Json, Error> {
        match (self, value) {
            (Self::Bool, Value::Bool(v)) => Ok(json!(v)),
            (Self::Signed, Value::Int(v)) => Ok(json!(v)),
            (Self::Unsigned, Value::UInt(v)) => Ok(json!(v)),
            (Self::Text, Value::Text(v)) => Ok(json!(v.as_ref())),
            (Self::Entity, Value::Entity(v)) => Ok(json!(id(*v))),
            (Self::Timestamp, Value::Timestamp(v)) => Ok(json!(v.unix_micros())),
            (Self::Decimal, Value::Decimal(v)) => Ok(json!(v.to_string())),
            _ => Err(Error::Encoding),
        }
    }
}

/// The remote action output, optional custom JSON input decoder, and
/// authorization subject. By default JSON request bodies decode directly into
/// `A` through `A::FIELDS` and `A::from_slots`, strictly rejecting unknown keys.
// v2-guard: law-trait
pub trait ActionCodec<A: WorthAction + WorthRow>: 'static {
    const JSON: Option<JsonAction<A, Self>> = None;
    type Output: Serialize;
    fn decode_input(json: &Json) -> Result<A, Error> {
        action::decode_action::<A>(json)
    }
    fn subject(_input: &A, principal: EntityId) -> EntityId {
        principal
    }
}

/// Bind the typed grouping fields and their key encoding once at mount.
// v2-guard: law-trait
pub trait GroupCodec<Q: WorthQuery>: QueryCodec<Q> {
    type Key: FieldType + Ord + Send + 'static;
    fn group<P>(live: Live<P, Q>) -> LiveGroup<P, Q, Self::Key>;
    const KEY: JsonGroupKey<Self::Key>;
}

/// The key encoder and its wire shape travel together. Custom encodings
/// serve normally but cannot be projected into a generated contract.
pub struct JsonGroupKey<K> {
    encode: fn(&K) -> Result<Json, Error>,
    canonical: bool,
}

impl<K> JsonGroupKey<K> {
    pub const fn custom(encode: fn(&K) -> Result<Json, Error>) -> Self {
        Self {
            encode,
            canonical: false,
        }
    }
}

impl<K: FieldType + Clone> JsonGroupKey<K> {
    pub const fn scalar() -> Self {
        Self {
            encode: |k| {
                Scalar::of(K::SHAPE.kind())
                    .ok_or(Error::Encoding)?
                    .encode(&k.clone().to_value().map_err(|_| Error::Encoding)?)
            },
            canonical: true,
        }
    }
}

fn selected<Q: WorthQuery, T>(
    slots: impl Iterator<Item = (usize, T)>,
) -> impl Iterator<Item = Result<(&'static FieldDecl, T), Error>> {
    let selection = Q::QUERY.selected();
    slots
        .filter(move |(i, _)| selection.is_empty() || selection.iter().any(|f| f.index() == *i))
        .map(|(i, slot)| Ok((Q::From::FIELDS.get(i).ok_or(Error::Encoding)?, slot)))
}

#[derive(Debug)]
pub(crate) enum Projection {
    Page(PageShape),
    Group(Scalar),
}

#[derive(Debug)]
pub(crate) struct PageShape {
    pub(crate) entity: &'static str,
    pub(crate) fields: Vec<(&'static str, Scalar)>,
}

#[derive(Debug)]
pub(crate) enum Unsupported {
    Codec,
    Shape(&'static str),
}

fn parameters<Q: WorthQuery, C: QueryCodec<Q>>() -> Result<(), Unsupported> {
    if C::PAGE.is_none() {
        return Err(Unsupported::Codec);
    }
    if !Q::QUERY.param_decls().is_empty() {
        return Err(Unsupported::Shape("query parameters"));
    }
    Ok(())
}

pub(crate) fn group_projection<Q: WorthQuery, C: GroupCodec<Q>>() -> Result<Projection, Unsupported>
{
    parameters::<Q, C>()?;
    if !C::KEY.canonical {
        return Err(Unsupported::Codec);
    }
    Scalar::of(C::Key::SHAPE.kind())
        .map(Projection::Group)
        .ok_or(Unsupported::Shape("group key"))
}

pub(crate) fn projection<Q: WorthQuery, C: QueryCodec<Q>>() -> Result<Projection, Unsupported> {
    parameters::<Q, C>()?;
    let fields = selected::<Q, _>(Q::From::FIELDS.iter().enumerate())
        .map(|item| {
            let (field, _) = item.map_err(|_| Unsupported::Shape("field index"))?;
            Ok((
                field.name(),
                Scalar::of(field.shape().kind()).ok_or(Unsupported::Shape(field.name()))?,
            ))
        })
        .collect::<Result<_, Unsupported>>()?;
    Ok(Projection::Page(PageShape {
        entity: Q::From::ROW_NAME,
        fields,
    }))
}

fn fields<'a, Q: WorthQuery, C: QueryCodec<Q>>(
    slots: impl Iterator<Item = (usize, Option<&'a DisclosedField>)>,
) -> Result<Json, Error> {
    let mut values = serde_json::Map::new();
    for item in selected::<Q, _>(slots) {
        let (decl, field) = item?;
        let name = decl.name();
        let value = match field.and_then(DisclosedField::value) {
            None => Json::Null,
            Some(Value::Stamp(_) | Value::Secret(_)) => return Err(Error::Encoding),
            Some(value) if C::PAGE.is_some() => Scalar::of(decl.shape().kind())
                .ok_or(Error::Encoding)?
                .encode(value)?,
            Some(value) => C::value(value)?,
        };
        values.insert(name.to_owned(), value);
    }
    Ok(Json::Object(values))
}

fn row<Q: WorthQuery, C: QueryCodec<Q>>(entity: &DisclosedEntity<Q::From>) -> Result<Json, Error> {
    Ok(json!({"id":id(entity.entity()),"fields":fields::<Q,C>(entity.fields())?}))
}

pub(crate) fn page<Q: WorthQuery, C: QueryCodec<Q>>(
    rows: &[DisclosedEntity<Q::From>],
) -> Result<Json, Error> {
    rows.iter()
        .map(row::<Q, C>)
        .collect::<Result<Vec<_>, _>>()
        .map(Json::Array)
}

pub(crate) enum Change {
    Page(Json, Option<Vec<Json>>),
    Pending,
    Quiet,
}

pub(crate) fn rows<Q: WorthQuery, C: QueryCodec<Q>>(
    held: &mut Vec<DisclosedEntity<Q::From>>,
    frame: Frame<QueryPage<Q::From>, Vec<RowDelta<Q::From>>>,
) -> Result<Change, Error> {
    let changes = match frame {
        Frame::Reset(page) => {
            *held = page.into_rows();
            None
        }
        Frame::Quiet => return Ok(Change::Quiet),
        Frame::Pending { .. } => return Ok(Change::Pending),
        Frame::Delta(deltas) => {
            let mut changes = Vec::new();
            for delta in deltas {
                match &delta {
                    RowDelta::Enter { at, row: added } => {
                        changes.push(json!({"Enter":{"at":at,"row":row::<Q,C>(added)?}}))
                    }
                    RowDelta::Leave(entity) => changes.push(json!({"Leave":{"id":id(*entity)}})),
                    RowDelta::Update {
                        entity,
                        fields: patch,
                    } => {
                        let patch = fields::<Q, C>(patch.iter())?;
                        if patch.as_object().is_some_and(|p| !p.is_empty()) {
                            changes.push(json!({"Update":{"id":id(*entity),"patch":patch}}));
                        }
                    }
                }
                delta.apply(held);
            }
            Some(changes)
        }
    };
    Ok(Change::Page(page::<Q, C>(held)?, changes))
}

pub(crate) fn groups<Q: WorthQuery, C: GroupCodec<Q>>(
    held: &mut BTreeMap<C::Key, Aggregate>,
    frame: Frame<BTreeMap<C::Key, Aggregate>, Vec<GroupDelta<C::Key>>>,
) -> Result<Change, Error> {
    let bucket = |key: &C::Key, a: &Aggregate| -> Result<Json, Error> {
        Ok(json!({"key":(C::KEY.encode)(key)?,"count":a.count,"sum":a.sum,"min":a.min,"max":a.max}))
    };
    let changes = match frame {
        Frame::Reset(all) => {
            *held = all;
            None
        }
        Frame::Quiet => return Ok(Change::Quiet),
        Frame::Pending { .. } => return Ok(Change::Pending),
        Frame::Delta(deltas) => {
            let mut changes = Vec::new();
            for delta in deltas {
                match delta {
                    GroupDelta::Upsert { key, aggregate } => {
                        changes.push(json!({"Upsert":bucket(&key,&aggregate)?}));
                        held.insert(key, aggregate);
                    }
                    GroupDelta::Remove { key } => {
                        changes.push(json!({"Remove":{"key":(C::KEY.encode)(&key)?}}));
                        held.remove(&key);
                    }
                }
            }
            Some(changes)
        }
    };
    Ok(Change::Page(
        Json::Array(
            held.iter()
                .map(|(k, a)| bucket(k, a))
                .collect::<Result<_, _>>()?,
        ),
        changes,
    ))
}
