//! The durable schedule frontier: one home row per (schedule, branch) that
//! says which activation and generation it tracks, how many occurrences
//! fired and when the last one did. The temporal state is rebuilt from it,
//! so reopening never fires an occurrence twice and never skips one.

use worth_id::{BranchId, EntityId, SchemaAspectId, TableId};
use worth_signal::{Gate, MissedTicks, Temporal, TemporalState, Tick};
use worth_value::{Timestamp, Value};

use crate::Error;
use worth_relational::{cell, Definition, RowKey, StoredCell, SystemCluster};

/// The schedule tick of a wall-clock instant: microseconds since the Unix
/// epoch, clamped at zero.
pub fn tick_of(instant: Timestamp) -> Tick {
    try_tick_of(instant).unwrap_or(Tick::ZERO)
}

/// [`tick_of`], refusing an instant before the epoch instead of clamping.
pub fn try_tick_of(instant: Timestamp) -> Option<Tick> {
    u64::try_from(instant.unix_micros()).ok().map(Tick::new)
}

/// The instant of an epoch tick, rounding any fractional tick up and
/// saturating past `i64::MAX` at [`Timestamp::MAX`].
pub fn timestamp_of(tick: Tick) -> Timestamp {
    tick.ceiling()
        .and_then(|at| i64::try_from(at.get()).ok())
        .map_or(Timestamp::MAX, Timestamp::from_unix_micros)
}

/// A schedule's frontier on one branch: its activation tick, the
/// generation it was activated under, how many times it fired and the
/// tick it last fired at.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub(crate) struct Frontier {
    activation: u64,
    pub(crate) generation: u64,
    fired: u64,
    last_fired: Option<u64>,
}

/// One firing of a schedule, identified for idempotency by its key.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Occurrence {
    schedule: EntityId,
    activation: u64,
    generation: u64,
    ordinal: u64,
    tick: Tick,
}

impl Occurrence {
    pub fn schedule(&self) -> EntityId {
        self.schedule
    }

    /// The 1-based count of this firing within its activation.
    pub fn ordinal(&self) -> u64 {
        self.ordinal
    }

    pub fn tick(&self) -> Tick {
        self.tick
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }
}

pub(crate) fn frontier_key(schedule: EntityId, branch: BranchId) -> RowKey {
    RowKey::system(SystemCluster::Frontiers, schedule, SchemaAspectId::new(0))
        .with_item(EntityId::new(TableId::new(0), branch.get(), 0))
}

impl Frontier {
    pub(crate) fn activated(definition: &Definition, now: Tick) -> Self {
        Self {
            activation: now.get(),
            generation: definition.generation,
            fired: 0,
            last_fired: None,
        }
    }

    pub(crate) fn cell(&self) -> StoredCell {
        let Self {
            activation,
            generation,
            fired,
            last_fired,
        } = *self;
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

    /// The combinator state this frontier stands for. Only firing decisions
    /// change a schedule's state after activation, so replaying the
    /// activation and the recorded firings rebuilds it exactly.
    fn hydrate(&self, temporal: Temporal) -> Result<TemporalState, Error> {
        let registration =
            temporal.decide(TemporalState::default(), true, Tick::new(self.activation));
        // First activation may already be due (e.g. an absolute reminder
        // after a pause). Only a recorded firing can consume that decision.
        let mut state = match registration.gate() {
            Gate::Eligible => TemporalState::default(),
            Gate::Suppressed | Gate::Deferred { .. } => registration.state(),
        };
        let Some(last) = self.last_fired else {
            return Ok(state);
        };
        if let Temporal::Interval {
            period,
            missed: MissedTicks::CatchUpAll,
        } = temporal
        {
            for earlier in 1..self.fired {
                let due = Tick::new(
                    self.activation
                        .saturating_add(period.get().saturating_mul(earlier)),
                );
                state = replay_fire(temporal, state, due)?;
            }
        }
        replay_fire(temporal, state, Tick::new(last))
    }
}

fn replay_fire(temporal: Temporal, state: TemporalState, at: Tick) -> Result<TemporalState, Error> {
    let decision = temporal.decide(state, false, at);
    match decision.gate() {
        Gate::Eligible => Ok(decision.state()),
        Gate::Suppressed | Gate::Deferred { .. } => Err(Error::Corrupt(
            "a recorded firing the combinator does not admit",
        )),
    }
}

/// What a schedule owes at `now`.
pub(crate) enum Due {
    Fire {
        occurrence: Occurrence,
        frontier: Frontier,
    },
    Wait(Option<Tick>),
}

pub(crate) fn due(definition: &Definition, frontier: &Frontier, now: Tick) -> Result<Due, Error> {
    let temporal = definition.spec.temporal();
    let state = frontier.hydrate(temporal)?;
    let decision = temporal.decide(state, false, now);
    Ok(match decision.gate() {
        Gate::Eligible => {
            let ordinal = frontier.fired + 1;
            Due::Fire {
                occurrence: Occurrence {
                    schedule: definition.spec.id(),
                    activation: frontier.activation,
                    generation: frontier.generation,
                    ordinal,
                    tick: now,
                },
                frontier: Frontier {
                    fired: ordinal,
                    last_fired: Some(now.get()),
                    ..*frontier
                },
            }
        }
        Gate::Deferred { until } => Due::Wait(Some(until)),
        Gate::Suppressed => Due::Wait(None),
    })
}
