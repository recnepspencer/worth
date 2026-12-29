//! Pure scheduling transitions. The writer checks the observed revision
//! before applying one, and publishes it together with both indexes.
use super::{deadline, EffectRetry, EffectState};
use crate::{EffectRecord, Error};
use worth_id::{HomeId, HomeIncarnation};

/// What a provider reported.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DriverOutcome {
    Accepted,
    Completed,
    Uncertain,
    Failed,
}

impl DriverOutcome {
    pub fn state(self) -> EffectState {
        match self {
            Self::Accepted => EffectState::Accepted,
            Self::Completed => EffectState::Completed,
            Self::Uncertain => EffectState::Uncertain,
            Self::Failed => EffectState::Failed,
        }
    }
}

/// Apply one revision selected by the Home writer, outside retry scheduling.
pub enum EffectRevision {
    Hold,
    WaitUntil(u64),
    WaitFor(u64),
    WakeAfter(u64),
    Quarantine,
    ResumeProbe(u64),
    RetireFlight,
    RenewFlight { owner: HomeIncarnation, until: u64 },
}

pub fn revise_effect(row: &mut EffectRecord, revision: EffectRevision) -> Result<(), Error> {
    use crate::EffectDisposition;
    row.bump()?;
    let p = &mut row.progress;
    match revision {
        EffectRevision::Hold => row.dispatchable = false,
        EffectRevision::WaitUntil(due) => {
            p.due = due;
            p.disposition = EffectDisposition::Waiting;
        }
        EffectRevision::WaitFor(anchor) => {
            p.disposition = EffectDisposition::Waiting;
            p.waiting_on = Some(anchor);
        }
        EffectRevision::WakeAfter(due) => {
            p.waiting_on = None;
            p.due = p.due.max(due);
        }
        EffectRevision::Quarantine => {
            p.waiting_on = None;
            p.disposition = EffectDisposition::Contradictory;
            p.reserved = 0;
        }
        EffectRevision::ResumeProbe(now) => {
            p.probes = 0;
            p.reserved = 0;
            p.due = now;
            p.disposition = EffectDisposition::Runnable;
        }
        EffectRevision::RetireFlight => row.state = EffectState::Uncertain,
        EffectRevision::RenewFlight { owner, until } => {
            p.due = until;
            row.state = EffectState::InFlight {
                incarnation: owner,
                claim: row.claims,
                lease_until: until,
            };
        }
    }
    Ok(())
}

/// Bind the provider key's generation floor immediately before reservation.
pub fn reserve_effect(
    row: &mut EffectRecord,
    generation: u64,
    owner: HomeIncarnation,
    now: u64,
    policy: EffectRetry,
) -> Result<bool, Error> {
    let max_sends = row.intent.max_sends.unwrap_or(policy.sends);
    if max_sends == 0 {
        return Err(Error::Schema("invalid effect send limit"));
    }
    row.claims = generation;
    row.bump()?;
    let p = &mut row.progress;
    if row.state == EffectState::Pending {
        if p.sends >= max_sends {
            p.disposition = crate::EffectDisposition::SendsExhausted;
            return Ok(false);
        }
        row.claims = row
            .claims
            .checked_add(1)
            .ok_or(Error::EffectState { effect: row.id })?;
        p.sends = p
            .sends
            .checked_add(1)
            .ok_or(Error::EffectState { effect: row.id })?;
        p.probes = 0;
        p.start = now;
        deadline(now, policy.max_runtime)?;
        p.due = deadline(now, policy.lease)?;
        row.state = EffectState::InFlight {
            incarnation: owner,
            claim: row.claims,
            lease_until: p.due,
        };
    } else {
        row.state = EffectState::Uncertain;
        if p.probes >= policy.probes {
            p.disposition = crate::EffectDisposition::ProbeExhausted;
            p.reserved = 0;
            return Ok(false);
        }
        p.probes = p
            .probes
            .checked_add(1)
            .ok_or(Error::EffectState { effect: row.id })?;
        p.reserved = deadline(now, policy.lease)?;
        p.due = p.reserved;
    }
    p.disposition = crate::EffectDisposition::Waiting;
    Ok(true)
}

/// A driver may be refused before release. A reconciled record already
/// carries the state selected by the provider report.
pub enum EffectSchedule {
    Send(Option<DriverOutcome>),
    Reconciled,
    /// The current generation is known to be running. A positive
    /// observation spends no unanswered-question budget.
    LiveUntil(u64),
}

pub fn schedule_effect(
    row: &mut EffectRecord,
    after: EffectSchedule,
    home: HomeId,
    now: u64,
    policy: EffectRetry,
) -> Result<(), Error> {
    if let EffectSchedule::Send(outcome) = after {
        row.state = outcome.map_or(EffectState::Pending, DriverOutcome::state);
    }
    row.bump()?;
    let p = &mut row.progress;
    p.reserved = 0;
    if row.state.is_terminal() {
        p.disposition = crate::EffectDisposition::Runnable;
        p.due = 0;
        return Ok(());
    }
    let probe = row.state != EffectState::Pending;
    if let EffectSchedule::LiveUntil(end) = after
        && probe
        && end > now
    {
        p.probes = p.probes.saturating_sub(1);
        p.due = end.min(deadline(now, policy.cap)?);
        p.disposition = crate::EffectDisposition::Waiting;
        return Ok(());
    }
    if probe && p.probes >= policy.probes {
        p.disposition = crate::EffectDisposition::ProbeExhausted;
        return Ok(());
    }
    let max_sends = row.intent.max_sends.unwrap_or(policy.sends);
    if !probe && p.sends >= max_sends {
        p.disposition = crate::EffectDisposition::SendsExhausted;
        return Ok(());
    }
    let n = if probe { p.probes.max(1) } else { p.sends };
    let delay = policy.delay(&row.intent.key(home), row.claims, probe, n);
    p.due = deadline(now, delay)?;
    p.disposition = crate::EffectDisposition::Waiting;
    Ok(())
}

/// Cancels a pending effect; refuses one that may already have been sent.
pub fn cancel(mut record: EffectRecord) -> Result<EffectRecord, Error> {
    match record.state {
        EffectState::Pending => {
            if record.progress.disposition == crate::EffectDisposition::Contradictory {
                return Err(Error::EffectAlreadySent { effect: record.id });
            }
            record.bump()?;
            record.progress.waiting_on = None;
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
pub fn reinstate(mut record: EffectRecord) -> Result<EffectRecord, Error> {
    if record.state == EffectState::Cancelled {
        record.bump()?;
        // The restored history owns the source versions again.
        record.released = false;
        record.state = EffectState::Pending;
    }
    Ok(record)
}

/// An effect an environment fork inherits: kept for inspection, never
/// dispatched by the fork.
pub fn inherit(mut record: EffectRecord) -> EffectRecord {
    // Even a terminal cancellation can return to Pending through redo.
    record.dispatchable = false;
    record
}
