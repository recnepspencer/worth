//! Durable operands of a disclosed name resolution. Variable-size operands
//! use spillable fields so a carrier list cannot exhaust the row's slots.
use super::Tail;
use crate::Error;
use worth_id::EntityId;
use worth_relational::ResolutionSelection as Selection;
use worth_value::{InlineBytes, Value};

pub(super) fn encode(selection: &Selection, row: &mut Vec<Value>) -> Result<(), Error> {
    match selection {
        Selection::Exact => row.push(Value::UInt(0)),
        Selection::AllDescendants => row.push(Value::UInt(1)),
        Selection::BoundedByCarriers(ids) => {
            let bytes: Vec<_> = ids.iter().flat_map(|id| id.to_le_bytes()).collect();
            row.extend([Value::UInt(2), Value::Bytes(InlineBytes::try_new(bytes)?)]);
        }
        Selection::KeepSide(side) => row.extend([Value::UInt(3), Value::UInt(*side)]),
        Selection::TypedSide {
            scheme,
            context,
            column,
        } => row.extend([
            Value::UInt(4),
            Value::UInt(u64::from(*scheme)),
            Value::Bytes(context.clone()),
            Value::Bytes(column.clone()),
        ]),
    }
    Ok(())
}

// Standing checks see a missing field for spilled operands. Actual memo
// decoding always supplies the loaded bytes.
fn operand(field: Option<&Value>) -> Option<InlineBytes> {
    match field {
        Some(Value::Bytes(bytes)) => Some(bytes.clone()),
        None => Some(InlineBytes::default()),
        _ => None,
    }
}

pub(super) fn decode<'a, 'v>(tail: Tail<'a, 'v>) -> Option<(Selection, Tail<'a, 'v>)> {
    match tail {
        [Some(Value::UInt(0)), rest @ ..] => Some((Selection::Exact, rest)),
        [Some(Value::UInt(1)), rest @ ..] => Some((Selection::AllDescendants, rest)),
        [Some(Value::UInt(2)), field, rest @ ..] => {
            let bytes = operand(*field)?;
            let (ids, extra) = bytes.as_bytes().as_chunks::<16>();
            if !extra.is_empty() {
                return None;
            }
            Some((
                Selection::BoundedByCarriers(
                    ids.iter().copied().map(EntityId::from_le_bytes).collect(),
                ),
                rest,
            ))
        }
        [Some(Value::UInt(3)), Some(Value::UInt(side)), rest @ ..] => {
            Some((Selection::KeepSide(*side), rest))
        }
        [Some(Value::UInt(4)), Some(Value::UInt(scheme)), context, column, rest @ ..] => Some((
            Selection::TypedSide {
                scheme: u32::try_from(*scheme).ok()?,
                context: operand(*context)?,
                column: operand(*column)?,
            },
            rest,
        )),
        _ => None,
    }
}
