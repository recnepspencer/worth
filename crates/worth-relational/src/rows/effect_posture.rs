//! Independent dispatch and schedule controls share one durable Home row.
//! Absent only by default on a primary. A fork seeds both explicitly.

use std::collections::BTreeSet;

use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::Value;

use crate::rows::{cell, Cell, RowKey, RowSpace, SystemCluster};
use crate::Error;

/// Which effects a home may dispatch.
// v2-guard: plain-data
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum EffectPosture {
    /// Every effect may be dispatched.
    #[default]
    Live,
    /// No effect may be dispatched.
    Inert,
    /// Only effects bound for these destinations may be dispatched.
    Scoped(BTreeSet<u64>),
}

impl EffectPosture {
    /// Whether an effect bound for `destination` may be dispatched.
    pub fn admits(&self, destination: u64) -> bool {
        match self {
            Self::Live => true,
            Self::Inert => false,
            Self::Scoped(destinations) => destinations.contains(&destination),
        }
    }

    pub(crate) fn of(rows: &RowSpace) -> Result<Self, Error> {
        Ok(HomePosture::of(rows)?.effects)
    }
}

/// Whether the Home operator permits schedules to advance.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SchedulePosture {
    /// Keep the frontier fixed, including already overdue occurrences.
    Paused,
    /// Admit firings according to each schedule's missed-tick policy.
    #[default]
    Running,
}

#[derive(Default, Eq, PartialEq)]
pub(crate) struct HomePosture {
    pub(crate) effects: EffectPosture,
    pub(crate) schedules: SchedulePosture,
}

impl HomePosture {
    pub(crate) const FORK: Self = Self {
        effects: EffectPosture::Inert,
        schedules: SchedulePosture::Paused,
    };

    pub(crate) fn of(rows: &RowSpace) -> Result<Self, Error> {
        let row = rows.get(&posture_key())?;
        Self::from_cell(row.as_ref().map(|row| row.cell()))
    }

    pub(crate) fn from_cell(row: Option<&Cell>) -> Result<Self, Error> {
        row.map_or_else(|| Ok(Self::default()), |fields| Self::decode(fields))
    }

    // Disjoint from the former leading effect tags (0..=2). In particular
    // no destination in a scoped allowlist can be mistaken for Running.
    const PAUSED: u64 = 3;
    const RUNNING: u64 = 4;

    pub(crate) fn cell(&self) -> Cell {
        let schedules = match self.schedules {
            SchedulePosture::Paused => Self::PAUSED,
            SchedulePosture::Running => Self::RUNNING,
        };
        let effects = match self.effects {
            EffectPosture::Live => 0,
            EffectPosture::Inert => 1,
            EffectPosture::Scoped(_) => 2,
        };
        let mut fields = vec![Value::UInt(schedules), Value::UInt(effects)];
        if let EffectPosture::Scoped(set) = &self.effects {
            fields.extend(set.iter().copied().map(Value::UInt));
        }
        cell(fields)
    }

    pub(crate) fn validate(key: &RowKey, row: Option<&Cell>) -> Result<(), Error> {
        if *key != posture_key() {
            return Err(Error::Corrupt("home posture key"));
        }
        Self::decode(row.ok_or(Error::Corrupt("deleted home posture"))?).map(drop)
    }

    fn decode(fields: &[Value]) -> Result<Self, Error> {
        const CORRUPT: Error = Error::Corrupt("home posture row");
        let [Value::UInt(timer), Value::UInt(tag), destinations @ ..] = fields else {
            return Err(CORRUPT);
        };
        let schedules = match *timer {
            Self::PAUSED => SchedulePosture::Paused,
            Self::RUNNING => SchedulePosture::Running,
            _ => return Err(CORRUPT),
        };
        let effects = match tag {
            0 if destinations.is_empty() => EffectPosture::Live,
            1 if destinations.is_empty() => EffectPosture::Inert,
            2 if destinations.len() <= super::MAX_DESTINATIONS => {
                let mut set = BTreeSet::new();
                for field in destinations {
                    let Value::UInt(id) = field else {
                        return Err(CORRUPT);
                    };
                    if set.last().is_some_and(|last| last >= id) {
                        return Err(CORRUPT);
                    }
                    set.insert(*id);
                }
                EffectPosture::Scoped(set)
            }
            _ => return Err(CORRUPT),
        };
        Ok(Self { effects, schedules })
    }
}

/// The one row holding both of a home's operator controls.
pub(crate) fn posture_key() -> RowKey {
    RowKey::system(
        SystemCluster::EffectPosture,
        EntityId::new(TableId::new(0), 0, 0),
        SchemaAspectId::new(0),
    )
}
