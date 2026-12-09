//! The schedule rows: a branch's schedule definition and the home's
//! per-branch firing frontier of it.

use worth_id::EntityId;
use worth_value::Value;

use super::super::cell::{cell, Cell};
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
    pub(crate) fn cell(self) -> Cell {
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

    pub(crate) fn decode(fields: &[Value]) -> Result<Self, Error> {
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

/// A schedule's frontier on one branch: its activation tick, the
/// generation it was activated under, how many times it fired and the
/// tick it last fired at.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct FrontierRow {
    pub(crate) activation: u64,
    pub(crate) generation: u64,
    pub(crate) fired: u64,
    pub(crate) last_fired: Option<u64>,
}

impl FrontierRow {
    pub(crate) fn cell(self) -> Cell {
        let Self {
            activation,
            generation,
            fired,
            last_fired,
        } = self;
        cell(vec![
            Value::UInt(activation),
            Value::UInt(generation),
            Value::UInt(fired),
            Value::UInt(last_fired.map_or(0, |tick| tick + 1)),
        ])
    }

    pub(crate) fn decode(fields: &[Value]) -> Result<Self, Error> {
        match *fields {
            [Value::UInt(activation), Value::UInt(generation), Value::UInt(fired), Value::UInt(last)] => {
                Ok(Self {
                    activation,
                    generation,
                    fired,
                    last_fired: last.checked_sub(1),
                })
            }
            _ => Err(Error::Corrupt("schedule frontier")),
        }
    }
}
