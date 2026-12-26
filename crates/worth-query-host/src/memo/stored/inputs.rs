//! One spillable byte field, independent of the column item budget.
use crate::Error;
use std::collections::BTreeSet;
use worth_id::{EntityId, SchemaAspectId};
use worth_value::{InlineBytes, Value};

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) enum Input {
    Row(EntityId),
    Aspect(EntityId, SchemaAspectId),
    Child(EntityId, usize),
}

pub(super) fn pack(inputs: &BTreeSet<Input>) -> Result<Value, Error> {
    let mut bytes = Vec::new();
    for input in inputs {
        let (tag, id, number) = match *input {
            Input::Row(id) => (0, id, 0),
            Input::Aspect(id, a) => (1, id, a.get()),
            Input::Child(id, i) => (
                2,
                id,
                u32::try_from(i).map_err(|_| Error::unsupported("memo", "invalid field index"))?,
            ),
        };
        bytes.push(tag);
        bytes.extend(id.to_le_bytes());
        bytes.extend(number.to_le_bytes());
    }
    Ok(Value::Bytes(InlineBytes::try_new(bytes)?))
}

pub(super) fn unpack(mut bytes: &[u8]) -> Option<BTreeSet<Input>> {
    let mut inputs = BTreeSet::new();
    while !bytes.is_empty() {
        let (&tag, rest) = bytes.split_first()?;
        let (id, rest) = rest.split_first_chunk::<16>()?;
        let (number, rest) = rest.split_first_chunk::<4>()?;
        let id = EntityId::from_le_bytes(*id);
        let n = u32::from_le_bytes(*number);
        inputs.insert(match tag {
            0 if n == 0 => Input::Row(id),
            1 => Input::Aspect(id, SchemaAspectId::new(n)),
            2 => Input::Child(id, worth_id::u32_to_usize(n)),
            _ => return None,
        });
        bytes = rest;
    }
    Some(inputs)
}
