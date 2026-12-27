//! Durable operands of a disclosed name resolution. Variable-size operands
//! use spillable fields so a carrier list cannot exhaust the row's slots.
use super::reads::Fields;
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

pub(super) fn decode(fields: &mut Fields<'_>) -> Option<Selection> {
    let operand = |fields: &mut Fields<'_>| {
        let Value::Bytes(bytes) = fields.0.split_off_first()? else {
            return None;
        };
        Some(bytes.clone())
    };
    Some(match fields.uint()? {
        0 => Selection::Exact,
        1 => Selection::AllDescendants,
        2 => {
            let bytes = operand(fields)?;
            let (ids, extra) = bytes.as_bytes().as_chunks::<16>();
            if !extra.is_empty() {
                return None;
            }
            Selection::BoundedByCarriers(ids.iter().copied().map(EntityId::from_le_bytes).collect())
        }
        3 => Selection::KeepSide(fields.uint()?),
        4 => Selection::TypedSide {
            scheme: u32::try_from(fields.uint()?).ok()?,
            context: operand(fields)?,
            column: operand(fields)?,
        },
        _ => return None,
    })
}
