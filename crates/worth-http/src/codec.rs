use crate::{wire::id, Error};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value as Json};
use std::collections::BTreeMap;
use worth_query_decl::{FieldType, WorthAction, WorthQuery, WorthRow};
use worth_query_host::{
    Aggregate, DisclosedEntity, DisclosedField, EntityId, Frame, GroupDelta, GroupFrame, Grouped,
    Live, PageFrame, RowDelta, Tick, Value,
};

/// Decode the canonical query parameters and encode its selected scalar values.
// v2-guard: law-trait
pub trait QueryCodec<Q: WorthQuery>: 'static {
    fn decode(params: &Json) -> Result<Q, Error>;

    fn value(value: &Value) -> Result<Json, Error> {
        match value {
            Value::Bool(v) => Ok(json!(v)),
            Value::Int(v) => Ok(json!(v)),
            Value::UInt(v) => Ok(json!(v)),
            Value::Text(v) => Ok(json!(v.as_ref())),
            Value::Entity(v) => Ok(json!(id(*v))),
            Value::Timestamp(v) => Ok(json!(v.unix_micros())),
            Value::Decimal(v) => Ok(json!(v.to_string())),
            Value::BigInt(_)
            | Value::Float(_)
            | Value::Date(_)
            | Value::Bytes(_)
            | Value::Blob(_)
            | Value::Name(_)
            | Value::Stamp(_)
            | Value::Secret(_) => Err(Error::Encoding),
        }
    }
}

/// The remote action input, disclosed result and authorization subject.
// v2-guard: law-trait
pub trait ActionCodec<A: WorthAction>: 'static {
    type Input: DeserializeOwned;
    type Output: Serialize;
    fn subject(_input: &Self::Input, principal: EntityId) -> EntityId {
        principal
    }
}

/// Bind the typed grouping fields and their key encoding once at mount.
// v2-guard: law-trait
pub trait GroupCodec<Q: WorthQuery>: QueryCodec<Q> {
    type Key: FieldType + Ord + Send + 'static;
    fn group<P>(live: Live<P, Q>) -> Live<P, Q, Grouped<Self::Key>>;
    fn key(key: &Self::Key) -> Json;
}

fn fields<'a, Q: WorthQuery, C: QueryCodec<Q>>(
    slots: impl Iterator<Item = (usize, Option<&'a DisclosedField>)>,
) -> Result<Json, Error> {
    let mut values = serde_json::Map::new();
    for (index, field) in slots {
        let selected = Q::QUERY.selected();
        if !selected.is_empty() && !selected.iter().any(|f| f.index() == index) {
            continue;
        }
        let name = Q::From::FIELDS.get(index).ok_or(Error::Encoding)?.name();
        let value = match field.and_then(DisclosedField::value) {
            None => Json::Null,
            Some(Value::Stamp(_) | Value::Secret(_)) => return Err(Error::Encoding),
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
    held: &mut BTreeMap<C::Key, Aggregate>,
    frame: GroupFrame<C::Key>,
) -> Result<Change, Error> {
    let bucket = |key: &C::Key, a: &Aggregate| json!({"key":C::key(key),"count":a.count,"sum":a.sum,"min":a.min,"max":a.max});
    let changes = match frame {
        Frame::Reset(all) => {
            *held = all;
            None
        }
        Frame::Quiet => return Ok(Change::Quiet),
        Frame::Pending { until } => return Ok(Change::Pending(until)),
        Frame::Delta(deltas) => {
            let mut changes = Vec::new();
            for delta in deltas {
                match delta {
                    GroupDelta::Upsert { key, aggregate } => {
                        changes.push(json!({"Upsert":bucket(&key,&aggregate)}));
                        held.insert(key, aggregate);
                    }
                    GroupDelta::Remove { key } => {
                        changes.push(json!({"Remove":{"key":C::key(&key)}}));
                        held.remove(&key);
                    }
                }
            }
            Some(changes)
        }
    };
    Ok(Change::Page(
        Json::Array(held.iter().map(|(k, a)| bucket(k, a)).collect()),
        changes,
    ))
}
