//! The causal slots of a durable row: its inputs in one spillable byte
//! field, independent of the column item budget, and the coordinate it names.
use crate::Error;
use std::collections::BTreeSet;
use worth_id::{BranchId, EntityId, SchemaAspectId};
use worth_relational::StoredCell;
use worth_value::{InlineBytes, Value};

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) enum Input {
    Row(EntityId),
    Aspect(EntityId, SchemaAspectId),
    Child(EntityId, usize),
}

impl Input {
    /// What `held` inputs cost a resident answer, in units of 64 bytes.
    pub(crate) const fn units(held: usize) -> usize {
        held.div_ceil(2)
    }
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

pub(super) fn unpack(mut bytes: &[u8]) -> Option<(BTreeSet<Input>, usize)> {
    let units = Input::units(bytes.len() / 21);
    if units > 65_536 {
        return None;
    }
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
    Some((inputs, units))
}

pub(super) type Coordinate = (EntityId, usize);

/// Reject other audiences before reading any spilled values.
pub(crate) fn subject(
    row: &StoredCell,
    branch: BranchId,
    audience: &[u8; 32],
) -> Option<Coordinate> {
    let (
        Some(Value::UInt(line)),
        Some(Value::Bytes(bound)),
        Some(Value::Entity(id)),
        Some(Value::UInt(index)),
    ) = (row.field(1), row.field(6), row.field(7), row.field(8))
    else {
        return None;
    };
    (*line == branch.get() && bound.as_bytes() == audience)
        .then_some((*id, usize::try_from(*index).ok()?))
}
