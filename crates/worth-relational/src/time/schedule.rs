//! Schedule definitions: branch rows, so a schedule forks, rewinds and
//! survives a merge with the state it acts on.

use worth_id::{EntityId, SchemaAspectId};
use worth_signal::{MissedTicks, Temporal, Tick, TickSpan};
use worth_value::Value;

use crate::rows::{cell, Cell, RowKey, Scope, SystemCluster};
use crate::Error;

/// A schedule: when the temporal combinator lets it, run action `action`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScheduleSpec {
    pub(crate) id: EntityId,
    pub(crate) temporal: Temporal,
    pub(crate) action: u64,
}

impl ScheduleSpec {
    pub fn new(id: EntityId, temporal: Temporal, action: u64) -> Self {
        Self {
            id,
            temporal,
            action,
        }
    }

    pub fn id(&self) -> EntityId {
        self.id
    }

    pub fn temporal(&self) -> Temporal {
        self.temporal
    }

    pub fn action(&self) -> u64 {
        self.action
    }
}

/// A stored definition: the spec, its generation, which moves every time
/// the schedule is redefined, and the principal that defined it, whose
/// rights every firing is re-authorized under.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Definition {
    pub(crate) spec: ScheduleSpec,
    pub(crate) generation: u64,
    pub(crate) actor: Option<EntityId>,
}

pub(crate) fn schedule_key(id: EntityId) -> RowKey {
    RowKey::system(
        Scope::Branch,
        SystemCluster::Schedules,
        id,
        SchemaAspectId::new(0),
    )
}

pub(crate) fn schedules_range() -> std::ops::RangeInclusive<RowKey> {
    RowKey::cluster_range(Scope::Branch, SystemCluster::Schedules.id())
}

fn span_of(raw: u64) -> Result<TickSpan, Error> {
    TickSpan::new(raw).ok_or(Error::Corrupt("schedule span"))
}

fn temporal_fields(temporal: Temporal) -> [u64; 3] {
    match temporal {
        Temporal::After(span) => [0, span.get(), 0],
        Temporal::AtOrAfter(tick) => [1, tick.get(), 0],
        Temporal::Debounce(span) => [2, span.get(), 0],
        Temporal::Throttle { window, leading } => [3, window.get(), u64::from(leading)],
        Temporal::StaleAfter(span) => [4, span.get(), 0],
        Temporal::Interval { period, missed } => [
            5,
            period.get(),
            match missed {
                MissedTicks::CatchUpAll => 0,
                MissedTicks::SkipToLatest => 1,
                MissedTicks::CollapseToOne => 2,
            },
        ],
    }
}

fn temporal_from(fields: [u64; 3]) -> Result<Temporal, Error> {
    Ok(match fields {
        [0, span, _] => Temporal::After(span_of(span)?),
        [1, tick, _] => Temporal::AtOrAfter(Tick::new(tick)),
        [2, span, _] => Temporal::Debounce(span_of(span)?),
        [3, window, leading] => Temporal::Throttle {
            window: span_of(window)?,
            leading: leading == 1,
        },
        [4, span, _] => Temporal::StaleAfter(span_of(span)?),
        [5, period, missed] => Temporal::Interval {
            period: span_of(period)?,
            missed: match missed {
                0 => MissedTicks::CatchUpAll,
                1 => MissedTicks::SkipToLatest,
                _ => MissedTicks::CollapseToOne,
            },
        },
        _ => return Err(Error::Corrupt("schedule combinator")),
    })
}

impl Definition {
    pub(crate) fn cell(&self) -> Cell {
        let [tag, a, b] = temporal_fields(self.spec.temporal);
        let mut fields = vec![
            Value::UInt(self.spec.action),
            Value::UInt(self.generation),
            Value::UInt(tag),
            Value::UInt(a),
            Value::UInt(b),
        ];
        fields.extend(self.actor.map(Value::Entity));
        cell(fields)
    }

    pub(crate) fn decode(id: EntityId, cell: &Cell) -> Result<Self, Error> {
        let (fields, actor) = match **cell {
            [ref fields @ .., Value::Entity(actor)] => (fields, Some(actor)),
            ref fields => (fields, None),
        };
        match *fields {
            [Value::UInt(action), Value::UInt(generation), Value::UInt(tag), Value::UInt(a), Value::UInt(b)] => {
                Ok(Self {
                    spec: ScheduleSpec {
                        id,
                        temporal: temporal_from([tag, a, b])?,
                        action,
                    },
                    generation,
                    actor,
                })
            }
            _ => Err(Error::Corrupt("schedule definition")),
        }
    }
}
