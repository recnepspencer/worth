//! Lower producer inputs once. Dynamic nodes forward tracked reads to the spine.

use worth_id::{SchemaAspectId, TableId};
use worth_query_decl::{FieldId, FieldType, WorthBinaryValue};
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

pub(super) fn projected<T: FieldType>(value: Option<&Value>) -> Result<Option<T>, Unproduced> {
    value.map(T::from_value).transpose().map_err(refusal)
}
