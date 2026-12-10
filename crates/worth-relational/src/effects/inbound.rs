//! Inbound completion: one path by which a provider's report about an
//! effect — a callback or the answer to a reconciliation poll — reaches the
//! ledger. A report is pinned to the home, the branch incarnation and the
//! effect it answers, so a report meant for another home (an environment
//! fork) or for an earlier incarnation of the branch is refused.

use worth_id::{BranchId, HomeId, HomeIncarnation};

use super::record::{EffectRecord, EffectState};
pub use crate::kernel::ReconcileOutcome;
use crate::kernel::{reconcile, Reconciled, Standing};
use crate::Error;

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
    let standing = match record.state {
        S::Pending => Standing::Pending,
        S::InFlight { .. } | S::Accepted => Standing::Sent,
        S::Uncertain => Standing::Uncertain,
        S::Completed => Standing::Completed,
        S::Failed => Standing::Failed,
        S::Cancelled => Standing::Cancelled,
    };
    let next = match reconcile(standing, outcome) {
        Reconciled::Unclaimed => return Ok(Inbound::RetryBeforeAcceptance),
        Reconciled::Already => return Ok(Inbound::AlreadyRecorded),
        Reconciled::Conflicting => {
            return Ok(Inbound::ConflictingReport {
                recorded: record.state,
            })
        }
        Reconciled::Complete => S::Completed,
        Reconciled::Resend => S::Pending,
        Reconciled::Hold => S::Uncertain,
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
