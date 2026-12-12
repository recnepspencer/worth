mod action;
use crate::{wire::id, Error};
pub(crate) use action::{ActionShape, FieldKind, JsonField};
pub use action::{JsonAction, JsonMember, JsonObject, JsonRecord, JsonValue};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value as Json};
use std::collections::BTreeMap;
use worth_query_decl::{
    FieldDecl, FieldType, TypeFingerprint, ValueKind, WorthAction, WorthQuery, WorthRow,
};
use worth_query_host::{
    Aggregate, DisclosedEntity, DisclosedField, EntityId, Frame, GroupDelta, GroupFrame, Grouped,
    Live, PageFrame, RowDelta, Tick, Value,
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
        Scalar::of(value.kind(), None)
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

/// The JSON representation, including the range of each integer.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub(crate) enum Scalar {
    Bool,
    I8,
    I16,
    I32,
    U8,
    U16,
    U32,
    Signed,
    Unsigned,
    Text,
    Entity,
    Decimal,
    Timestamp,
}

impl Scalar {
    pub(crate) fn wide(self) -> bool {
        matches!(self, Self::Signed | Self::Unsigned | Self::Timestamp)
    }

    // Storage widens narrow integers. Preserve the declaration on the wire,
    // including nullable fields, rather than inferring width from a value.
    fn of(kind: ValueKind, id: Option<TypeFingerprint>) -> Option<Self> {
        use ValueKind as K;
        fn is<T: FieldType>(id: Option<TypeFingerprint>) -> bool {
            id == Some(T::IDENTITY) || id == Some(Option::<T>::IDENTITY)
        }
        Some(match kind {
            K::Int if is::<i8>(id) => Self::I8,
            K::Int if is::<i16>(id) => Self::I16,
            K::Int if is::<i32>(id) => Self::I32,
            K::UInt if is::<u8>(id) => Self::U8,
            K::UInt if is::<u16>(id) => Self::U16,
            K::UInt if is::<u32>(id) => Self::U32,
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
            (Self::I8 | Self::I16 | Self::I32 | Self::Signed, Value::Int(v)) => Ok(json!(v)),
            (Self::U8 | Self::U16 | Self::U32 | Self::Unsigned, Value::UInt(v)) => Ok(json!(v)),
            (Self::Text, Value::Text(v)) => Ok(json!(v.as_ref())),
            (Self::Entity, Value::Entity(v)) => Ok(json!(id(*v))),
            (Self::Timestamp, Value::Timestamp(v)) => Ok(json!(v.unix_micros())),
            (Self::Decimal, Value::Decimal(v)) => Ok(json!(v.to_string())),
            _ => Err(Error::Encoding),
        }
    }
}

/// The remote action input, disclosed result and authorization subject.
// v2-guard: law-trait
pub trait ActionCodec<A: WorthAction>: 'static {
    const JSON: Option<JsonAction<A, Self>> = None;
    type Input: DeserializeOwned + 'static;
    type Output: Serialize + 'static;
    fn subject(_input: &Self::Input, principal: EntityId) -> EntityId {
        principal
    }
}

/// Bind the typed grouping fields and their key encoding once at mount.
// v2-guard: law-trait
pub trait GroupCodec<Q: WorthQuery>: QueryCodec<Q> {
    type Key: FieldType + Ord + Send + 'static;
    fn group<P>(live: Live<P, Q>) -> Live<P, Q, Grouped<Self::Key>>;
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
                Scalar::of(K::SHAPE.kind(), Some(K::IDENTITY))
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

#[derive(Debug, serde::Serialize)]
pub(crate) enum Projection {
    Page(PageShape),
    Group(Scalar),
}

#[derive(Debug, serde::Serialize)]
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
    Scalar::of(C::Key::SHAPE.kind(), Some(C::Key::IDENTITY))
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
                Scalar::of(field.shape().kind(), Some(field.identity()))
                    .ok_or(Unsupported::Shape(field.name()))?,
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
            Some(value) if C::PAGE.is_some() => {
                Scalar::of(decl.shape().kind(), Some(decl.identity()))
                    .ok_or(Error::Encoding)?
                    .encode(value)?
            }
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
    Pending(Tick),
    Quiet,
}

pub(crate) fn rows<Q: WorthQuery, C: QueryCodec<Q>>(
    held: &mut Vec<DisclosedEntity<Q::From>>,
    frame: PageFrame<Q::From>,
) -> Result<Change, Error> {
    let changes = match frame {
        Frame::Reset(page) => {
            *held = page.into_rows();
            None
        }
        Frame::Quiet => return Ok(Change::Quiet),
        Frame::Pending { until } => return Ok(Change::Pending(until)),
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
    held: &mut BTreeMap<C::Key, (Aggregate, bool)>,
    frame: GroupFrame<C::Key>,
) -> Result<Change, Error> {
    let bucket = |key: &C::Key, a: &Aggregate| -> Result<Json, Error> {
        Ok(json!({"key":(C::KEY.encode)(key)?,"count":a.count,"sum":a.sum,"min":a.min,"max":a.max}))
    };
    let mut changes = match frame {
        Frame::Reset(all) => {
            *held = all.into_iter().map(|(k, a)| (k, (a, false))).collect();
            None
        }
        Frame::Quiet => return Ok(Change::Quiet),
        Frame::Pending { until } => return Ok(Change::Pending(until)),
        Frame::Delta(deltas) => {
            let mut changes = Vec::new();
            for delta in deltas {
                match delta {
                    GroupDelta::Upsert { key, aggregate } => {
                        held.insert(key, (aggregate, true));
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
    // Removals precede upserts in final key order. Encoded keys need not
    // sort like their Rust values, so publish positions from the reset page.
    let mut page = Vec::with_capacity(held.len());
    for (key, (aggregate, changed)) in held {
        let item = bucket(key, aggregate)?;
        if std::mem::take(changed)
            && let Some(delta) = &mut changes
        {
            delta.push(json!({"Upsert":{"at":page.len(),"bucket":item}}));
        }
        page.push(item);
    }
    Ok(Change::Page(Json::Array(page), changes))
}
