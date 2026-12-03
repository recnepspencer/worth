//! Idle request-lane Signal states that an installed Bridge lends to later
//! lanes.
//!
//! Signal execution is runtime-affine, so every managed request lane owns
//! its Signal runtime while it serves a request. An idle runtime need not be
//! rebuilt for the next lane: building one and declaring the lane's atomic
//! execution node cost about 400 allocations per commit. A lane's state
//! returns here only from its custody's last owner and only when
//! `release_decision` finds it verifiably idle; any other state is dropped
//! exactly as an unpooled lane's is.
use std::sync::{Arc, Mutex, PoisonError};

use super::BridgeSignalState;

/// Idle lane states one installed Bridge retains.
pub(crate) const IDLE_LANE_CAPACITY: usize = 4;
/// Leases one lane state serves before it is dropped. Whatever per-request
/// residue its Signal runtime keeps, a reused state carries at most this many
/// leases' worth.
pub(crate) const LANE_LEASE_CAPACITY: u32 = 64;
/// Retained Signal request history (terminal request records, lifecycle
/// history, denied completions and retry lineage) at which a lane state is
/// not reused.
pub(crate) const LANE_HISTORY_CAPACITY: u64 = 64;

/// The idle lane states of one installed Bridge, shared by its clones.
#[derive(Default)]
pub(crate) struct IdleRequestLanes {
    idle: Mutex<Vec<IdleLane>>,
}

struct IdleLane {
    state: BridgeSignalState,
    served_leases: u32,
}

/// A lane state on loan: where it returns and how many leases it served.
pub(crate) struct LaneLease {
    lanes: Arc<IdleRequestLanes>,
    served_leases: u32,
}

/// What a finished lane's state looked like when its custody ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LaneIdleFacts {
    pub(crate) poisoned: bool,
    pub(crate) runtime_present: bool,
    pub(crate) owner_services_sealed: bool,
    pub(crate) pending_observations: bool,
    pub(crate) in_flight_requests: u64,
    /// The lane's last request ended other than fulfilled: refused,
    /// cancelled, rejected, timed out or superseded.
    pub(crate) unsettled_request: bool,
    /// A declaration other than the shared atomic execution identity, or a
    /// live Signal node or observer no declaration accounts for.
    pub(crate) foreign_state: bool,
    pub(crate) retained_history: u64,
}

/// Whether a finished lane's state is reused or dropped, and why.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LaneRelease {
    Retained,
    Discarded(LaneDiscard),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LaneDiscard {
    Poisoned,
    NoRuntime,
    SealedRuntime,
    PendingObservations,
    InFlightRequest,
    UnsettledRequest,
    ForeignState,
    LeaseCapacity,
    HistoryCapacity,
    PoolFull,
}

impl IdleRequestLanes {
    /// An idle lane state, or a fresh one when none is idle.
    pub(crate) fn lend(self: &Arc<Self>) -> (BridgeSignalState, LaneLease) {
        let idle = self
            .idle
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop();
        let (state, served_leases) = match idle {
            Some(lane) => (lane.state, lane.served_leases),
            None => (BridgeSignalState::default(), 0),
        };
        let lease = LaneLease {
            lanes: Arc::clone(self),
            served_leases,
        };
        (state, lease)
    }

    #[cfg(test)]
    pub(crate) fn idle_len(&self) -> usize {
        self.idle.lock().unwrap().len()
    }
}

impl LaneLease {
    #[cfg(test)]
    pub(crate) fn served_leases(&self) -> u32 {
        self.served_leases
    }

    /// Returns a finished lane's state when `release_decision` retains it;
    /// otherwise the state is dropped here, outside the pool lock.
    pub(crate) fn release(self, state: BridgeSignalState, facts: LaneIdleFacts) -> LaneRelease {
        let served_leases = self.served_leases.saturating_add(1);
        let precheck = release_decision(facts, served_leases, 0);
        if precheck != LaneRelease::Retained {
            return precheck;
        }
        let mut idle = self
            .lanes
            .idle
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let decision = release_decision(facts, served_leases, idle.len());
        if decision == LaneRelease::Retained {
            idle.push(IdleLane {
                state,
                served_leases,
            });
        }
        drop(idle);
        decision
    }
}

/// The reuse rule: a lane state returns only when nothing a finished request
/// held can reach the next one, within the lease, history and pool bounds.
pub(crate) fn release_decision(
    facts: LaneIdleFacts,
    served_leases: u32,
    idle_lanes: usize,
) -> LaneRelease {
    let discard = if facts.poisoned {
        Some(LaneDiscard::Poisoned)
    } else if !facts.runtime_present {
        Some(LaneDiscard::NoRuntime)
    } else if facts.owner_services_sealed {
        Some(LaneDiscard::SealedRuntime)
    } else if facts.pending_observations {
        Some(LaneDiscard::PendingObservations)
    } else if facts.in_flight_requests != 0 {
        Some(LaneDiscard::InFlightRequest)
    } else if facts.unsettled_request {
        Some(LaneDiscard::UnsettledRequest)
    } else if facts.foreign_state {
        Some(LaneDiscard::ForeignState)
    } else if served_leases >= LANE_LEASE_CAPACITY {
        Some(LaneDiscard::LeaseCapacity)
    } else if facts.retained_history >= LANE_HISTORY_CAPACITY {
        Some(LaneDiscard::HistoryCapacity)
    } else if idle_lanes >= IDLE_LANE_CAPACITY {
        Some(LaneDiscard::PoolFull)
    } else {
        None
    };
    discard.map_or(LaneRelease::Retained, LaneRelease::Discarded)
}

#[cfg(test)]
#[path = "idle_lanes_tests.rs"]
mod tests;
