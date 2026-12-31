//! Lower producer inputs once. Dynamic nodes forward tracked reads to the spine.

use worth_id::{SchemaAspectId, TableId};
use worth_query_decl::lowering::FieldType;
use worth_query_decl::{lowering::FieldId, WorthBinaryValue};
use worth_relational::{IndexQuery, LinkedInput, LinkedTarget, ProducerDefect, ProducerStop};
use worth_value::{decode_admitted, encode_column, DecodeBudget, RawBytes, Value};

use super::{refusal::codec, Layouts};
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

pub(super) type Link = (worth_query_decl::lowering::LinkedInput, LinkedInput);

pub(super) fn links(
    layouts: &Layouts,
    inputs: &[worth_query_decl::lowering::LinkedInput],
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

pub(super) fn exact(value: &Value) -> Result<IndexQuery, ProducerStop> {
    let key = value.ordered_key().ok_or(ProducerDefect::Codec)?;
    Ok(IndexQuery::Neighbor {
        end: Some(key.clone()),
        key,
        predecessor: false,
        inclusive: true,
    })
}

pub(super) fn bytes<T: WorthBinaryValue>(value: &T) -> Result<RawBytes, ProducerStop> {
    let column = encode_column(value).map_err(codec)?;
    Ok(RawBytes::try_new(column.into_vec()).map_err(codec)?)
}

pub(super) fn stored<T: WorthBinaryValue>(raw: &[u8]) -> Result<T, ProducerStop> {
    Ok(decode_admitted(raw, DecodeBudget::STORED).map_err(codec)?)
}

pub(super) fn projected<T: FieldType>(value: Option<&Value>) -> Result<Option<T>, ProducerStop> {
    Ok(value.map(T::from_value).transpose().map_err(codec)?)
}
