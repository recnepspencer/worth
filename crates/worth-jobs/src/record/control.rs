//! Attempt-local progress and cancellation transitions.
use super::{entity, JobRun, CANCELLED, CANCELLING, COMPLETED, PENDING, REFUSED, RUNNING};
use crate::{Error, JobProgress};
use std::time::Duration;
use worth_query_host::{PrincipalId, Timestamp};

impl JobRun {
    pub(crate) fn validate_state(&self) -> Result<(), Error> {
        if let Some(branch) = self.intake() {
            self.disposition(branch)?;
        }
        match self.state {
            PENDING | RUNNING | COMPLETED | REFUSED | CANCELLING | CANCELLED => Ok(()),
            _ => Err(Error::Corrupt),
        }
    }

    pub(crate) fn requester(&self) -> Result<PrincipalId, Error> {
        entity(self.requester.as_bytes())
    }

    pub(crate) fn cancelling(&self) -> bool {
        self.state == CANCELLING
    }

    pub(crate) fn cancel(&mut self, now: Timestamp) -> Result<(), Error> {
        self.state = match self.state {
            PENDING | CANCELLED => CANCELLED,
            RUNNING | CANCELLING if now >= self.expires_at || self.fenced >= self.attempt => {
                CANCELLED
            }
            RUNNING | CANCELLING => CANCELLING,
            COMPLETED | REFUSED => return Err(Error::JobEnded),
            _ => return Err(Error::Corrupt),
        };
        Ok(())
    }

    pub(crate) fn acknowledge(&mut self) -> Result<(), Error> {
        if !self.cancelling() {
            return Err(Error::StaleAttempt);
        }
        self.state = CANCELLED;
        Ok(())
    }

    pub(crate) fn renew(
        &mut self,
        now: Timestamp,
        progress: Option<JobProgress>,
    ) -> Result<Timestamp, Error> {
        if let Some(progress) = progress {
            if !(self.progress..=10_000).contains(&progress.basis_points) {
                return Err(Error::InvalidProgress);
            }
            self.progress = progress.basis_points;
        }
        let next = now
            .checked_add_whole_micros(Duration::from_micros(self.lease))
            .map_err(|_| Error::InvalidConfig)?;
        self.expires_at = self.expires_at.max(next.min(self.until));
        Ok(self.expires_at)
    }

    pub(crate) fn releases_uploads(&self, before: &Self) -> bool {
        self.state != RUNNING || self.attempt != before.attempt || self.fenced >= self.attempt
    }
}
