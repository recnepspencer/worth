//! Lower producer inputs once. Dynamic nodes forward tracked reads to the spine.
use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_query_decl::{
    EntityRef, FieldId, FieldRef, FieldType, ProducerDecl, WorthBinaryValue, WorthRelation,
    WorthRow,
};
use worth_relational::{IndexQuery, LinkedInput, LinkedTarget, Unproduced};
use worth_value::{decode_admitted, encode_column, DecodeBudget, InlineBytes, Value};

use super::{refusal, Layouts};
use crate::schema::EntityLayout;
use crate::Error;

pub(super) fn layout<'l>(
    layouts: &'l Layouts,
    name: &'static str,
) -> Result<&'l EntityLayout, Error> {
    layouts
        .get(&TableId::derive(name))
        .ok_or(Error::Undeclared { name })
}

pub(super) fn aspect_of(layouts: &Layouts, field: FieldId) -> Result<SchemaAspectId, Error> {
    layout(layouts, field.row())?.aspect_of(field.index())
}

pub(super) type Link = (worth_query_decl::LinkedInput, LinkedInput);

pub(super) fn links(
    layouts: &Layouts,
    inputs: &[worth_query_decl::LinkedInput],
) -> Result<Vec<Link>, Error> {
    let mut links = Vec::new();
    for input in inputs {
        let target = if input.keyed_child().is_some() {
            LinkedTarget::KeyedChild
        } else {
            input
                .back()
                .map_or(LinkedTarget::Direct, |r| LinkedTarget::Back(r.kind().get()))
        };
        let link = LinkedInput {
            relation: input.relation().kind().get(),
            target,
            field: aspect_of(layouts, input.field())?,
        };
        links.push((*input, link));
    }
    Ok(links)
}

pub(super) enum ReadOp {
    Field(EntityId, SchemaAspectId),
    Linked(EntityId, LinkedInput),
    Class(EntityId, SchemaAspectId, IndexQuery),
    Charge(u64),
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

pub(super) fn linked<R: WorthRelation, T: FieldType, const I: u16>(
    read: &mut DirectRead<'_>,
    links: &[Link],
    from: EntityRef<R::From>,
    field: FieldRef<R::To, T, I>,
) -> Result<Option<T>, Unproduced> {
    let input = ProducerDecl::linked_field::<R, T, I>(field);
    let Some((_, link)) = links.iter().find(|(d, _)| *d == input) else {
        return denied(read);
    };
    let values = read(ReadOp::Linked(from.id(), *link))?;
    projected(values.first())
}

pub(super) fn projected<T: FieldType>(value: Option<&Value>) -> Result<Option<T>, Unproduced> {
    value.map(T::from_value).transpose().map_err(refusal)
}

pub(super) fn charge(read: &mut DirectRead<'_>, units: u64) -> Result<(), Unproduced> {
    read(ReadOp::Charge(units)).map(drop)
}

pub(super) fn denied<T>(read: &mut DirectRead<'_>) -> Result<T, Unproduced> {
    read(ReadOp::Denied)?;
    Err(Unproduced::refused("undeclared settled input"))
}
