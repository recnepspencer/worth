//! Coordinates posted by a durable memo. The packed body stays inline.
use crate::Error;
use std::collections::BTreeSet;
use worth_id::{EntityId, SchemaAspectId};
use worth_value::{InlineBytes, Value};

/// The canonical representation bound for a reading and its durable metadata.
pub const MAX_READING_UNITS: usize = 1 << 16;

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub enum MemoInput {
    Row(EntityId),
    Aspect(EntityId, SchemaAspectId),
    Child(EntityId, usize),
}

impl MemoInput {
    /// What `held` inputs cost a resident answer, in units of 64 bytes.
    pub const fn units(held: usize) -> usize {
        held.div_ceil(2)
    }
}

pub(crate) fn pack(inputs: &BTreeSet<MemoInput>, row: &mut Vec<Value>) -> Result<(), Error> {
    let mut bytes = Vec::new();
    for input in inputs {
        let (tag, id, number) = match *input {
            MemoInput::Row(id) => (0, id, 0),
            MemoInput::Aspect(id, a) => (1, id, a.get()),
            MemoInput::Child(id, i) => (
                2,
                id,
                u32::try_from(i).map_err(|_| Error::Corrupt("memo field index"))?,
            ),
        };
        bytes.push(tag);
        bytes.extend(id.to_le_bytes());
        bytes.extend(number.to_le_bytes());
    }
    // Keep routes inline even when the output spills. Replay and retirement
    // must update the index without opening a single blob.
    let chunks = bytes.chunks(21 * 750);
    row.push(Value::UInt(worth_id::usize_to_u64(chunks.len())));
    for chunk in chunks {
        row.push(Value::Bytes(InlineBytes::try_new(chunk.to_vec())?));
    }
    Ok(())
}

pub(crate) fn unpack<'a>(
    field: impl Fn(usize) -> Option<&'a Value>,
) -> Option<(BTreeSet<MemoInput>, usize)> {
    let Value::UInt(n) = field(0)? else {
        return None;
    };
    let chunks = usize::try_from(*n).ok()?;
    let mut inputs = BTreeSet::new();
    let mut count = 0;
    for i in 1..=chunks {
        let Value::Bytes(part) = field(i)? else {
            return None;
        };
        let mut bytes = part.as_bytes();
        while !bytes.is_empty() {
            count += 1;
            if MemoInput::units(count) > MAX_READING_UNITS {
                return None;
            }
            let (&tag, rest) = bytes.split_first()?;
            let (id, rest) = rest.split_first_chunk::<16>()?;
            let (number, rest) = rest.split_first_chunk::<4>()?;
            let id = EntityId::from_le_bytes(*id);
            let n = u32::from_le_bytes(*number);
            inputs.insert(match tag {
                0 if n == 0 => MemoInput::Row(id),
                1 => MemoInput::Aspect(id, SchemaAspectId::new(n)),
                2 => MemoInput::Child(id, worth_id::u32_to_usize(n)),
                _ => return None,
            });
            bytes = rest;
        }
    }
    Some((inputs, chunks.checked_add(1)?))
}

use super::StoredCell;
pub(crate) fn offset(row: &StoredCell) -> Option<usize> {
    let Value::UInt(n) = row.field(5)? else {
        return None;
    };
    let chunks = usize::try_from(*n).ok()?;
    (chunks < row.len()).then_some(chunks + 1)
}
