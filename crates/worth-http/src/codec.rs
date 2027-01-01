mod action;
use crate::{entity_id::id, framing::Head, Error};
pub(crate) use action::ActionShape;
pub(crate) use action::{decode_action, decode_field_value, encode_row};
pub use action::{serialize_output, OutputField, WireOutput};
use serde::de::DeserializeOwned;
pub use serde_json::Value as OutputJson;
use serde_json::{json, Value as Json};

use worth_query_decl::lowering::{FieldType, PageSpec, Value, ValueKind, WorthAction, WorthRow};
use worth_query_decl::{lowering::DisclosedField, lowering::FieldDecl};
use worth_query_host::{
    Aggregate, DisclosedEntity, Frame, GroupDelta, LiveGroup, LivePage, RowDelta,
};

pub(crate) fn params<Q: PageSpec>(input: &Json) -> Result<Vec<Option<Value>>, Error> {
    let decls = Q::QUERY.param_decls();
    if input.is_null() && decls.is_empty() {
        return Ok(Vec::new());
    }
    let object = input.as_object().ok_or(Error::Invalid)?;
    if object.len() != decls.len() {
        return Err(Error::Invalid);
    }
    decls
        .iter()
        .map(|param| {
            let field = Q::From::FIELDS
                .get(param.field().index())
                .ok_or(Error::Configuration)?;
            let raw = object.get(param.wire_name()).ok_or(Error::Invalid)?;
            if raw.is_null() && field.shape().is_optional() {
                Ok(None)
            } else {
                decode_field_value(field.shape().kind(), raw).map(Some)
            }
        })
        .collect()
}

pub(crate) fn decode<Q: PageSpec>(input: &Json) -> Result<Q, Error> {
    Q::from_params(&params::<Q>(input)?).map_err(|_| Error::Invalid)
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
    I8,
    U8,
    I16,
    U16,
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
    pub(crate) fn bounds(self) -> Option<(i64, i64)> {
        match self {
            Self::I8 => Some((i64::from(i8::MIN), i64::from(i8::MAX))),
            Self::I16 => Some((i64::from(i16::MIN), i64::from(i16::MAX))),
            Self::I32 => Some((i64::from(i32::MIN), i64::from(i32::MAX))),
            Self::U8 => Some((0, i64::from(u8::MAX))),
            Self::U16 => Some((0, i64::from(u16::MAX))),
            Self::U32 => Some((0, i64::from(u32::MAX))),
            Self::Signed
            | Self::Unsigned
            | Self::Timestamp
            | Self::Decimal
            | Self::Entity
            | Self::Text
            | Self::Bool => None,
        }
    }
    pub(crate) fn of_field(decl: &FieldDecl) -> Option<Self> {
        use worth_query_decl::lowering::FieldType;
        let id = decl.identity().identity_tag();
        macro_rules! narrow {
            ($($ty:ty => $kind:ident),*)=>{$(
                if id==<$ty>::IDENTITY.identity_tag() || id==<Option<$ty>>::IDENTITY.identity_tag(){
                    return Some(Self::$kind);
                }
            )*}
        }
        narrow!(i8=>I8,u8=>U8,i16=>I16,u16=>U16,i32=>I32,u32=>U32);
        Self::of(decl.shape().kind())
    }

    pub(crate) fn of(kind: ValueKind) -> Option<Self> {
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
            (Self::I32 | Self::Signed, Value::Int(v)) => Ok(json!(v)),
            (Self::U32 | Self::Unsigned, Value::UInt(v)) => Ok(json!(v)),
            (Self::Text, Value::Text(v)) => Ok(json!(v.as_ref())),
            (Self::Entity, Value::Entity(v)) => Ok(json!(id(*v))),
            (Self::Timestamp, Value::Timestamp(v)) => Ok(json!(v.unix_micros())),
            (Self::Decimal, Value::Decimal(v)) => Ok(json!(v.to_string())),
            _ => Err(Error::Encoding),
        }
    }
}

fn selected<Q: PageSpec, T>(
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
    pub(crate) params: Vec<(&'static str, Scalar)>,
    pub(crate) nullable: Vec<&'static str>,
    pub(crate) entity: &'static str,
    pub(crate) fields: Vec<(&'static str, Scalar)>,
}

#[derive(Debug)]
pub(crate) enum Unsupported {
    Codec,
    Shape(&'static str),
}

pub(crate) fn projection<Q: PageSpec>() -> Result<Projection, Unsupported> {
    let mut nullable = Vec::new();
    let params = Q::QUERY
        .param_decls()
        .iter()
        .map(|param| {
            if !matches!(param.op(), worth_query_decl::lowering::ParamOp::Compare(_)) {
                return Err(Unsupported::Shape(param.name()));
            }
            let field = Q::From::FIELDS
                .get(param.field().index())
                .ok_or(Unsupported::Shape(param.name()))?;
            if field.shape().is_optional() {
                nullable.push(param.wire_name());
            }
            Ok((
                param.wire_name(),
                Scalar::of_field(field).ok_or(Unsupported::Shape(param.name()))?,
            ))
        })
        .collect::<Result<_, Unsupported>>()?;
    let fields = selected::<Q, _>(Q::From::FIELDS.iter().enumerate())
        .map(|item| {
            let (field, _) = item.map_err(|_| Unsupported::Shape("field index"))?;
            Ok((
                field.wire_name(),
                Scalar::of_field(field).ok_or(Unsupported::Shape(field.wire_name()))?,
            ))
        })
        .collect::<Result<_, Unsupported>>()?;
    Ok(Projection::Page(PageShape {
        params,
        nullable,
        entity: Q::From::ROW_NAME,
        fields,
    }))
}

fn fields<'a, Q: PageSpec>(
    slots: impl Iterator<Item = (usize, Option<&'a DisclosedField>)>,
) -> Result<Json, Error> {
    let mut values = serde_json::Map::new();
    for item in selected::<Q, _>(slots) {
        let (decl, field) = item?;
        let name = decl.wire_name();
        let value = match field.and_then(DisclosedField::value) {
            None => Json::Null,
            Some(Value::Stamp(_) | Value::Secret(_)) => return Err(Error::Encoding),
            Some(value) => Scalar::of(decl.shape().kind())
                .ok_or(Error::Encoding)?
                .encode(value)?,
        };
        values.insert(name.to_owned(), value);
    }
    Ok(Json::Object(values))
}

fn row<Q: PageSpec>(entity: &DisclosedEntity<Q::From>) -> Result<Json, Error> {
    Ok(json!({"id":id(entity.entity()),"fields":fields::<Q>(entity.fields())?}))
}

pub(crate) fn page<Q: PageSpec>(rows: &[DisclosedEntity<Q::From>]) -> Result<Json, Error> {
    rows.iter()
        .map(row::<Q>)
        .collect::<Result<Vec<_>, _>>()
        .map(Json::Array)
}

pub(crate) enum Change {
    Page(Json, Option<Vec<Json>>, Option<worth_query_host::Cursor>),
    Pending,
    Retry,
    Quiet,
}

pub(crate) fn rows<P, Q: PageSpec>(live: &mut LivePage<P, Q>) -> Result<Change, Error> {
    let changes = match live.poll()? {
        Frame::Reset(page) => {
            return Ok(Change::Page(
                self::page::<Q>(page.rows())?,
                None,
                page.next().cloned(),
            ))
        }
        Frame::Quiet => return Ok(Change::Quiet),
        Frame::Pending { .. } => return Ok(Change::Pending),
        Frame::Delta(deltas) => {
            let mut changes = Vec::new();
            for delta in deltas {
                match &delta {
                    RowDelta::Enter { at, row: added } => {
                        changes.push(json!({"Enter":{"at":at,"row":row::<Q>(added)?}}))
                    }
                    RowDelta::Leave(entity) => changes.push(json!({"Leave":{"id":id(*entity)}})),
                    RowDelta::Update {
                        entity,
                        fields: patch,
                    } => {
                        let patch = fields::<Q>(patch.iter())?;
                        if patch.as_object().is_some_and(|p| !p.is_empty()) {
                            changes.push(json!({"Update":{"id":id(*entity),"patch":patch}}));
                        }
                    }
                }
            }
            Some(changes)
        }
    };
    let page = live
        .admitted_rows()
        .map(|entity| row::<Q>(&entity))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Change::Page(
        Json::Array(page),
        changes,
        live.admitted_next().cloned(),
    ))
}

pub(crate) fn groups<P, Q: PageSpec, K: FieldType + Ord + Clone>(
    live: &mut LiveGroup<P, Q, K>,
) -> Result<Change, Error> {
    let encode = |k: &K| {
        Scalar::of(K::SHAPE.kind())
            .ok_or(Error::Encoding)?
            .encode(&k.clone().to_value().map_err(|_| Error::Encoding)?)
    };
    let bucket = |key: &K, a: &Aggregate| -> Result<Json, Error> {
        Ok(json!({"key":encode(key)?,"count":a.count,"sum":a.sum,"min":a.min,"max":a.max}))
    };
    let (all, changes) = match live.poll()? {
        Frame::Reset(all) => (all, None),
        Frame::Quiet => return Ok(Change::Quiet),
        Frame::Pending { .. } => return Ok(Change::Pending),
        Frame::Delta(deltas) => {
            let mut changes = Vec::new();
            for delta in deltas {
                match delta {
                    GroupDelta::Upsert { key, aggregate } => {
                        changes.push(json!({"Upsert":bucket(&key,&aggregate)?}));
                    }
                    GroupDelta::Remove { key } => {
                        changes.push(json!({"Remove":{"key":encode(&key)?}}));
                    }
                }
            }
            (live.admitted_groups()?, Some(changes))
        }
    };
    Ok(Change::Page(
        Json::Array(
            all.iter()
                .map(|(k, a)| bucket(k, a))
                .collect::<Result<_, _>>()?,
        ),
        changes,
        None,
    ))
}

pub(crate) const QUORUM_VERBS: [&str; 3] = ["plan", "approve", "execute"];
pub(crate) fn native_projection<Q: WorthRow, R: WorthRow>() -> Result<Projection, Unsupported> {
    let describe = |f: &FieldDecl| {
        Ok((
            f.wire_name(),
            Scalar::of_field(f).ok_or(Unsupported::Shape(f.wire_name()))?,
        ))
    };
    Ok(Projection::Page(PageShape {
        nullable: Q::FIELDS
            .iter()
            .filter(|field| field.shape().is_optional())
            .map(FieldDecl::wire_name)
            .collect(),
        params: Q::FIELDS.iter().map(describe).collect::<Result<_, _>>()?,
        entity: R::ROW_NAME,
        fields: R::FIELDS
            .iter()
            .filter(|f| action::disclosed(f))
            .map(describe)
            .collect::<Result<_, _>>()?,
    }))
}
