//! The effect state machine. Every transition is pure: it takes a ledger
//! record and returns the next one or refuses, and the home commits the
//! result. A claim is fenced by home, incarnation and claim generation, so a
//! worker of a dead process, or one whose claim was superseded, can never
//! settle an effect.

use worth_id::{HomeId, HomeIncarnation};

use super::record::{EffectRecord, EffectState};
use crate::Error;

/// A worker's right to send one effect: the generation it claimed and the
/// home and incarnation it claimed under.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EffectClaim {
    home: HomeId,
    pub(crate) effect: u64,
    pub(crate) incarnation: HomeIncarnation,
    pub(crate) claim: u64,
}

impl EffectClaim {
    pub fn home_id(&self) -> HomeId {
        self.home
    }

    pub fn effect(&self) -> u64 {
        self.effect
    }

    pub fn incarnation(&self) -> HomeIncarnation {
        self.incarnation
    }

    pub fn generation(&self) -> u64 {
        self.claim
    }

    /// A replacement claim's lease never extends this worker's right to send.
    pub(crate) fn lease_until(self, state: EffectState) -> Option<u64> {
        if let EffectState::InFlight {
            incarnation,
            claim,
            lease_until,
        } = state
            && incarnation == self.incarnation
            && claim == self.claim
        {
            return Some(lease_until);
        }
        None
    }
}

/// What a provider reported.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DriverOutcome {
    Accepted,
    Completed,
    Uncertain,
    Failed,
}

impl DriverOutcome {
    fn state(self) -> EffectState {
        match self {
            Self::Accepted => EffectState::Accepted,
            Self::Completed => EffectState::Completed,
            Self::Uncertain => EffectState::Uncertain,
            Self::Failed => EffectState::Failed,
        }
    }
}

/// Claims `record` for a worker of `incarnation` until `lease_until`. A
/// pending effect, or one in flight under an expired lease or a dead
/// incarnation, may be claimed; the claim generation always moves forward.
pub(crate) fn claim(
    mut record: EffectRecord,
    (home, incarnation): (HomeId, HomeIncarnation),
    now: u64,
    lease_until: u64,
) -> Result<(EffectRecord, EffectClaim), Error> {
    let claimable = record.dispatchable
        && match record.state {
            EffectState::Pending => true,
            EffectState::InFlight {
                incarnation: holder,
                lease_until: until,
                ..
            } => holder != incarnation || until <= now,
            EffectState::Accepted
            | EffectState::Completed
            | EffectState::Uncertain
            | EffectState::Failed
            | EffectState::Cancelled => false,
        };
    if !claimable {
        return Err(Error::EffectState { effect: record.id });
    }
    record.claims += 1;
    record.state = EffectState::InFlight {
        incarnation,
        claim: record.claims,
        lease_until,
    };
    let claim = EffectClaim {
        home,
        effect: record.id,
        incarnation,
        claim: record.claims,
    };
    Ok((record, claim))
}

/// Settles a current claim. Only the driver that has not yet called the
/// provider can return an unsent claim to pending (no outcome).
pub(crate) fn settle(
    mut record: EffectRecord,
    claim: EffectClaim,
    (home, live): (HomeId, HomeIncarnation),
    outcome: Option<DriverOutcome>,
) -> Result<EffectRecord, Error> {
    let current = match record.state {
        EffectState::InFlight { .. } => claim.lease_until(record.state).is_some(),
        EffectState::Accepted => outcome.is_some() && record.claims == claim.claim,
        EffectState::Pending
        | EffectState::Completed
        | EffectState::Uncertain
        | EffectState::Failed
        | EffectState::Cancelled => false,
    };
    if !current || claim.home != home || claim.incarnation != live || claim.effect != record.id {
        return Err(Error::StaleClaim { effect: record.id });
    }
    record.state = outcome.map_or(EffectState::Pending, DriverOutcome::state);
    Ok(record)
}

/// Records what reconciling an uncertain effect with its provider found.
/// Allowed after branch deletion or a change of authorization: the ledger
/// is a home row and answers to the home alone.
pub(crate) fn reconcile(
    mut record: EffectRecord,
    outcome: DriverOutcome,
) -> Result<EffectRecord, Error> {
    match record.state {
        EffectState::Uncertain | EffectState::Accepted | EffectState::InFlight { .. } => {
            record.state = outcome.state();
            Ok(record)
        }
        EffectState::Pending
        | EffectState::Completed
        | EffectState::Failed
        | EffectState::Cancelled => Err(Error::EffectState { effect: record.id }),
    }
}

/// Cancels a pending effect; refuses one that may already have been sent.
pub(crate) fn cancel(mut record: EffectRecord) -> Result<EffectRecord, Error> {
    match record.state {
        EffectState::Pending => {
            record.state = EffectState::Cancelled;
            Ok(record)
        }
        EffectState::Cancelled => Ok(record),
        EffectState::InFlight { .. }
        | EffectState::Accepted
        | EffectState::Completed
        | EffectState::Uncertain
        | EffectState::Failed => Err(Error::EffectAlreadySent { effect: record.id }),
    }
}

/// Reinstates an effect an undo cancelled, when a redo re-applies its
/// commit: the same record, under the same id the commit names, so a later
/// undo cancels it again. Nothing was sent, so nothing can be sent twice.
pub(crate) fn reinstate(mut record: EffectRecord) -> EffectRecord {
    if record.state == EffectState::Cancelled {
        record.state = EffectState::Pending;
    }
    record
}

/// An effect an environment fork inherits: kept for inspection, never
/// dispatched by the fork.
pub(crate) fn inherit(mut record: EffectRecord) -> EffectRecord {
    // Even a terminal cancellation can return to Pending through redo.
    record.dispatchable = false;
    record
}
