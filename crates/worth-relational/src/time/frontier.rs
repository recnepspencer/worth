//! The durable schedule frontier: one home row per (schedule, branch) that
//! says which activation and generation it tracks, how many occurrences
//! fired and when the last one did. The temporal state is rebuilt from it,
//! so reopening never fires an occurrence twice and never skips one.

use sha2::{Digest, Sha256};
use worth_id::{BranchId, EntityId, SchemaAspectId, TableId};
use worth_signal::{Gate, MissedTicks, Temporal, TemporalState, Tick};
use worth_value::Value;

use super::schedule::Definition;
use crate::rows::{cell, Cell, RowKey, Scope, SystemCluster};
use crate::Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Frontier {
    pub(crate) activation: u64,
    pub(crate) generation: u64,
    pub(crate) fired: u64,
    pub(crate) last_fired: Option<u64>,
}

/// One firing of a schedule, identified for idempotency by its key.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Occurrence {
    pub(crate) schedule: EntityId,
    pub(crate) activation: u64,
    pub(crate) generation: u64,
    pub(crate) ordinal: u64,
    pub(crate) tick: Tick,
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

    /// Unique across schedules, activations, generations and firings.
    pub fn occurrence_key(&self) -> [u8; 32] {
        let mut hash = Sha256::new();
        hash.update(b"worth.relational.occurrence\0");
        hash.update(self.schedule.to_le_bytes());
        hash.update(self.activation.to_le_bytes());
        hash.update(self.generation.to_le_bytes());
        hash.update(self.ordinal.to_le_bytes());
        hash.finalize().into()
    }
}

pub(crate) fn frontier_key(schedule: EntityId, branch: BranchId) -> RowKey {
    RowKey::system(
        Scope::Home,
        SystemCluster::Frontiers,
        schedule,
        SchemaAspectId::new(0),
    )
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

    pub(crate) fn cell(&self) -> Cell {
        cell(vec![
            Value::UInt(self.activation),
            Value::UInt(self.generation),
            Value::UInt(self.fired),
            Value::UInt(self.last_fired.map_or(0, |tick| tick + 1)),
        ])
    }

    pub(crate) fn decode(cell: &Cell) -> Result<Self, Error> {
        match **cell {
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
    pub(crate) fn hydrate(&self, temporal: Temporal) -> Result<TemporalState, Error> {
        let mut state = temporal
            .decide(TemporalState::default(), true, Tick::new(self.activation))
            .state();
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
        _ => Err(Error::Corrupt(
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
    let state = frontier.hydrate(definition.spec.temporal)?;
    let decision = definition.spec.temporal.decide(state, false, now);
    Ok(match decision.gate() {
        Gate::Eligible => {
            let ordinal = frontier.fired + 1;
            Due::Fire {
                occurrence: Occurrence {
                    schedule: definition.spec.id,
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
