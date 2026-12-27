//! Direct tracked read forwarding and binary encoding helpers for dynamic
//! keyed child nodes. Every read goes straight to `worth-signal`'s `DerivedReads`
//! with zero secondary decision or replay log.
use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId};
use worth_query_decl::{FieldRef, FieldType, WorthBinaryValue, WorthRow};
use worth_relational::{IndexQuery, LinkedInput, Unproduced};
use worth_value::{decode_admitted, encode_column, DecodeBudget, InlineBytes, Value};

use super::refusal;
use crate::schema::EntityLayout;

pub(super) enum ReadOp {
    Field(EntityId, SchemaAspectId),
    Linked(EntityId, LinkedInput),
    Class(EntityId, SchemaAspectId, IndexQuery),
    Denied,
}

pub(super) type DirectRead<'a> = dyn FnMut(ReadOp) -> Result<Vec<Value>, Unproduced> + 'a;

pub(super) fn exact(value: &Value) -> Result<IndexQuery, Unproduced> {
    let key = value
        .ordered_key()
        .ok_or_else(|| Unproduced::refused("invalid ordered membership key"))?;
    Ok(IndexQuery::Neighbor {
        end: Some(key.clone()),
        key,
        predecessor: false,
        inclusive: true,
    })
}

pub(super) fn bytes<T: WorthBinaryValue>(value: &T) -> Result<InlineBytes, Unproduced> {
    InlineBytes::try_new(encode_column(value).map_err(refusal)?.into_vec()).map_err(refusal)
}

pub(super) fn stored<T: WorthBinaryValue>(raw: &[u8]) -> Result<T, Unproduced> {
    decode_admitted(raw, DecodeBudget::STORED).map_err(refusal)
}

pub(super) fn values(cell: Option<Arc<[Value]>>) -> Vec<Value> {
    cell.as_deref().unwrap_or_default().to_vec()
}

pub(super) fn field<R: WorthRow, T: FieldType, const I: u16>(
    read: &mut DirectRead<'_>,
    layout: &EntityLayout,
    row: EntityId,
    field: FieldRef<R, T, I>,
) -> Result<(T, Option<Value>), Unproduced> {
    let slot = layout.slot(field.index()).map_err(refusal)?;
    let cell = read(ReadOp::Field(row, slot.aspect))?;
    let value = slot.value(&cell).map_err(refusal)?;
    let parsed = T::read_slot(value.as_ref(), field.name()).map_err(refusal)?;
    Ok((parsed, value))
}

pub(super) fn linked<T: FieldType>(
    read: &mut DirectRead<'_>,
    from: EntityId,
    link: LinkedInput,
) -> Result<Option<T>, Unproduced> {
    let values = read(ReadOp::Linked(from, link))?;
    values
        .first()
        .map(T::from_value)
        .transpose()
        .map_err(refusal)
}

pub(super) fn denied<T>(read: &mut DirectRead<'_>) -> Result<T, Unproduced> {
    read(ReadOp::Denied)?;
    Err(Unproduced::refused("undeclared settled input"))
}
