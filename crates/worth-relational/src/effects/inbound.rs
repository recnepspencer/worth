//! Inbound completion: one path by which a provider's report about an
//! effect — a callback or the answer to a reconciliation poll — reaches the
//! ledger. A report is pinned to the home, the branch incarnation and the
//! effect it answers, so a report meant for another home (an environment
//! fork) or for an earlier incarnation of the branch is refused.

use worth_id::{BranchId, HomeId, HomeIncarnation};

use super::record::{EffectRecord, EffectState};
use crate::Error;

/// What a provider reports became of an effect.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReconcileOutcome {
    /// It executed.
    Confirmed,
    /// It provably never executed, so it may be sent again.
    ProvenNotExecuted,
    /// The provider cannot tell yet.
    StillUncertain,
}

/// The effect a report answers.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct EffectPin {
    pub home: HomeId,
    pub branch: BranchId,
    pub incarnation: HomeIncarnation,
    pub effect: u64,
}

/// What the ledger did with a report.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Inbound<R> {
    /// The report moved the effect; `R` is what recording it published.
    Recorded(R),
    /// The ledger already holds what the report says.
    AlreadyRecorded,
    /// The effect was never claimed for sending, so no provider can know
    /// of it yet; nothing was written and the report may be retried.
    RetryBeforeAcceptance,
    /// The report contradicts the ledger's settled `recorded` state; the
    /// ledger keeps it.
    ConflictingReport { recorded: EffectState },
}

/// Decides `outcome` against `record`: the next record to write, or what
/// to answer without writing.
pub(crate) fn report(
    mut record: EffectRecord,
    outcome: ReconcileOutcome,
) -> Result<Inbound<EffectRecord>, Error> {
    use EffectState as S;
    use ReconcileOutcome as O;
    let next = match (record.state, outcome) {
        (S::Pending, _) => return Ok(Inbound::RetryBeforeAcceptance),
        (S::Uncertain, O::StillUncertain)
        | (S::Completed, O::Confirmed | O::StillUncertain)
        | (S::Failed | S::Cancelled, O::ProvenNotExecuted | O::StillUncertain) => {
            return Ok(Inbound::AlreadyRecorded)
        }
        (recorded @ (S::Completed | S::Failed | S::Cancelled), _) => {
            return Ok(Inbound::ConflictingReport { recorded })
        }
        (S::InFlight { .. } | S::Accepted | S::Uncertain, O::Confirmed) => S::Completed,
        (S::InFlight { .. } | S::Accepted | S::Uncertain, O::ProvenNotExecuted) => S::Pending,
        (S::InFlight { .. } | S::Accepted, O::StillUncertain) => S::Uncertain,
    };
    record.state = next;
    Ok(Inbound::Recorded(record))
}

/// Refuses a report whose pin does not name `record` in `home`.
pub(crate) fn check_pin(record: &EffectRecord, home: HomeId, pin: &EffectPin) -> Result<(), Error> {
    let answers = pin.home == home
        && pin.effect == record.id
        && pin.branch == record.origin
        && pin.incarnation == record.origin_incarnation;
    if answers {
        Ok(())
    } else {
        Err(Error::EffectPinMismatch { effect: pin.effect })
    }
}
