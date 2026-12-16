//! The schedule row: a branch's schedule definition.

use worth_id::EntityId;
use worth_value::Value;

use super::super::cell::{cell, StoredCell};
use crate::Error;

/// A schedule definition: its action, generation, temporal combinator as
/// a tag and two operands, and the principal that defined it, if any.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ScheduleRow {
    pub(crate) action: u64,
    pub(crate) generation: u64,
    pub(crate) temporal: [u64; 3],
    pub(crate) actor: Option<EntityId>,
}

impl ScheduleRow {
    pub(crate) fn cell(self) -> StoredCell {
        let Self {
            action,
            generation,
            temporal: [tag, a, b],
            actor,
        } = self;
        let mut fields = vec![
            Value::UInt(action),
            Value::UInt(generation),
            Value::UInt(tag),
            Value::UInt(a),
            Value::UInt(b),
        ];
        fields.extend(actor.map(Value::Entity));
        cell(fields)
    }

    pub(crate) fn decode(cell: &StoredCell) -> Result<Self, Error> {
        let fields = cell.fields()?;
        let (fields, actor) = match *fields {
            [ref fields @ .., Value::Entity(actor)] => (fields, Some(actor)),
            ref fields => (fields, None),
        };
        match *fields {
            [Value::UInt(action), Value::UInt(generation), Value::UInt(tag), Value::UInt(a), Value::UInt(b)] => {
                Ok(Self {
                    action,
                    generation,
                    temporal: [tag, a, b],
                    actor,
                })
            }
            _ => Err(Error::Corrupt("schedule definition")),
        }
    }
}
