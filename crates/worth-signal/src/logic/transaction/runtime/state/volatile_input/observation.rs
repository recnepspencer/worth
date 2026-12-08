//! Freshness is published on its own aspect of the live input node.
use super::{require_input, VALUE, VOLATILE_INPUT_REVISION};
use crate::data::aspect::{Aspect, AspectVersion};
use crate::data::error::SignalError;
use crate::data::graph::SignalGraph;
use crate::data::handle::NodeId;
use crate::data::temporal::ClockTick;

pub(crate) const VOLATILE_OBSERVATION_REVISION: Aspect = Aspect::new(2);
const OBSERVATION_TICK: Aspect = Aspect::new(3);
const STALE: Aspect = Aspect::new(4);

/// The sample and freshness published by a process-local Signal source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolatileInputObservation {
    Absent,
    Fresh {
        value: u64,
        observed_at: ClockTick,
    },
    Stale {
        last_value: u64,
        expired_at: ClockTick,
    },
}

pub(crate) fn observe_freshness(
    graph: &SignalGraph,
    node: NodeId,
) -> Result<VolatileInputObservation, SignalError> {
    require_input(graph, node)?;
    Ok(VolatileInputObservation::from_version(
        &graph.node_aspect_version(node)?,
    ))
}

impl VolatileInputObservation {
    fn from_version(version: &AspectVersion) -> Self {
        if version.get(VOLATILE_INPUT_REVISION) == 0 {
            return Self::Absent;
        }
        let value = version.get(VALUE);
        let tick = ClockTick::new(version.get(OBSERVATION_TICK));
        if version.get(STALE) == 0 {
            Self::Fresh {
                value,
                observed_at: tick,
            }
        } else {
            Self::Stale {
                last_value: value,
                expired_at: tick,
            }
        }
    }

    pub(super) fn prepare(
        self,
        current: &AspectVersion,
    ) -> Result<Option<AspectVersion>, SignalError> {
        if self == Self::from_version(current) {
            return Ok(None);
        }
        let (value, tick, stale) = match self {
            Self::Fresh { value, observed_at } => (value, observed_at, 0),
            Self::Stale {
                last_value,
                expired_at,
            } => (last_value, expired_at, 1),
            Self::Absent => {
                return Err(SignalError::invalid_input(
                    "an observation must contain a sample",
                ))
            }
        };
        let payload_revision = current.get(VOLATILE_INPUT_REVISION);
        let payload_changed = payload_revision == 0 || current.get(VALUE) != value;
        let payload_revision = revision_after(payload_revision, payload_changed)?;
        let observation_revision =
            revision_after(current.get(VOLATILE_OBSERVATION_REVISION), true)?;
        Ok(Some(AspectVersion::from_updates([
            (VOLATILE_INPUT_REVISION, payload_revision),
            (VALUE, value),
            (VOLATILE_OBSERVATION_REVISION, observation_revision),
            (OBSERVATION_TICK, tick.get()),
            (STALE, stale),
        ])))
    }
}

fn revision_after(revision: u64, changed: bool) -> Result<u64, SignalError> {
    revision
        .checked_add(u64::from(changed))
        .ok_or_else(|| SignalError::invalid_input("volatile input revision exhausted"))
}
