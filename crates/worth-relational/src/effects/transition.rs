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
    pub(crate) fn state(self) -> EffectState {
        match self {
            Self::Accepted => EffectState::Accepted,
            Self::Completed => EffectState::Completed,
            Self::Uncertain => EffectState::Uncertain,
            Self::Failed => EffectState::Failed,
        }
    }
}

impl EffectRecord {
    pub(crate) fn bump(&mut self) -> Result<(), Error> {
        self.progress.revision = self
            .progress
            .revision
            .checked_add(1)
            .ok_or(Error::EffectState { effect: self.id })?;
        Ok(())
    }
    pub(crate) fn reserve(
        &mut self,
        owner: HomeIncarnation,
        now: u64,
        policy: EffectRetry,
    ) -> Result<bool, Error> {
        self.bump()?;
        let p = &mut self.progress;
        if self.state == EffectState::Pending {
            if p.sends >= policy.sends {
                p.disposition = crate::EffectDisposition::SendsExhausted;
                return Ok(false);
            }
            self.claims = self
                .claims
                .checked_add(1)
                .ok_or(Error::EffectState { effect: self.id })?;
            p.sends = p
                .sends
                .checked_add(1)
                .ok_or(Error::EffectState { effect: self.id })?;
            p.probes = 0;
            p.start = now;
            deadline(now, policy.max_runtime)?;
            p.due = deadline(now, policy.lease)?;
            self.state = EffectState::InFlight {
                incarnation: owner,
                claim: self.claims,
                lease_until: p.due,
            };
        } else {
            self.state = EffectState::Uncertain;
            if p.probes >= policy.probes {
                p.disposition = crate::EffectDisposition::ProbeExhausted;
                p.reserved = 0;
                return Ok(false);
            }
            p.probes = p
                .probes
                .checked_add(1)
                .ok_or(Error::EffectState { effect: self.id })?;
            p.reserved = deadline(now, policy.lease)?;
            p.due = p.reserved;
        }
        p.disposition = crate::EffectDisposition::Waiting;
        Ok(true)
    }
    pub(crate) fn schedule(
        &mut self,
        home: HomeId,
        now: u64,
        policy: EffectRetry,
    ) -> Result<(), Error> {
        self.bump()?;
        let p = &mut self.progress;
        p.reserved = 0;
        if self.state.is_terminal() {
            p.disposition = crate::EffectDisposition::Runnable;
            p.due = 0;
            return Ok(());
        }
        let probe = self.state != EffectState::Pending;
        if probe && p.probes >= policy.probes {
            p.disposition = crate::EffectDisposition::ProbeExhausted;
            return Ok(());
        }
        if !probe && p.sends >= policy.sends {
            p.disposition = crate::EffectDisposition::SendsExhausted;
            return Ok(());
        }
        let n = if probe { p.probes.max(1) } else { p.sends };
        let delay = policy.delay(&self.intent.key(home), self.claims, probe, n);
        p.due = deadline(now, delay)?;
        p.disposition = crate::EffectDisposition::Waiting;
        Ok(())
    }
}

/// Cancels a pending effect; refuses one that may already have been sent.
pub(crate) fn cancel(mut record: EffectRecord) -> Result<EffectRecord, Error> {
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
pub(crate) fn reinstate(mut record: EffectRecord) -> Result<EffectRecord, Error> {
    if record.state == EffectState::Cancelled {
        record.bump()?;
        record.state = EffectState::Pending;
    }
    Ok(record)
}

/// An effect an environment fork inherits: kept for inspection, never
/// dispatched by the fork.
pub(crate) fn inherit(mut record: EffectRecord) -> EffectRecord {
    // Even a terminal cancellation can return to Pending through redo.
    record.dispatchable = false;
    record
}
