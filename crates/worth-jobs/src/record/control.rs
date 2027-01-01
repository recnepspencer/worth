//! Attempt-local progress and cancellation transitions.
use super::{
    entity, JobRun, RunState, CANCELLED, CANCELLING, COMPLETED, EXPIRED, PENDING, REFUSED, RUNNING,
};
use crate::{Error, JobProgress};
use worth_query_decl::{EntityId, Timestamp};

pub(crate) trait RunControl: Sized {
    fn validate_state(&self) -> Result<(), Error>;
    fn requester(&self) -> Result<EntityId, Error>;
    fn cancelling(&self) -> bool;
    fn cancel(&mut self, now: Timestamp) -> Result<(), Error>;
    fn acknowledge(&mut self) -> Result<(), Error>;
    fn renew(&mut self, now: Timestamp, progress: Option<JobProgress>) -> Result<Timestamp, Error>;
    fn releases_uploads(&self, before: &Self) -> bool;
}

impl RunControl for JobRun {
    fn validate_state(&self) -> Result<(), Error> {
        if let Some(branch) = self.intake() {
            self.disposition(branch)?;
        }
        match self.state {
            PENDING | RUNNING | COMPLETED | REFUSED | CANCELLING | CANCELLED | EXPIRED => Ok(()),
            _ => Err(Error::Corrupt),
        }
    }

    fn requester(&self) -> Result<EntityId, Error> {
        entity(self.requester.as_bytes())
    }

    fn cancelling(&self) -> bool {
        self.state == CANCELLING
    }

    fn cancel(&mut self, now: Timestamp) -> Result<(), Error> {
        self.state = match self.state {
            PENDING | CANCELLED => CANCELLED,
            RUNNING | CANCELLING if now >= self.expires_at || self.fenced >= self.attempt => {
                CANCELLED
            }
            RUNNING | CANCELLING => CANCELLING,
            COMPLETED | REFUSED | EXPIRED => return Err(Error::JobEnded),
            _ => return Err(Error::Corrupt),
        };
        Ok(())
    }

    fn acknowledge(&mut self) -> Result<(), Error> {
        if !self.cancelling() {
            return Err(Error::StaleAttempt);
        }
        self.state = CANCELLED;
        Ok(())
    }

    fn renew(&mut self, now: Timestamp, progress: Option<JobProgress>) -> Result<Timestamp, Error> {
        if let Some(progress) = progress {
            if !(self.progress..=10_000).contains(&progress.basis_points) {
                return Err(Error::InvalidProgress);
            }
            self.progress = progress.basis_points;
        }
        let asked = super::requested_end(now, self.lease, self.deadline)?;
        self.expires_at = Timestamp::from_unix_micros(crate::kernel::lease_end(
            self.expires_at.unix_micros(),
            asked.unix_micros(),
            self.until.unix_micros(),
        ));
        Ok(self.expires_at)
    }

    fn releases_uploads(&self, before: &Self) -> bool {
        self.state != RUNNING || self.attempt != before.attempt || self.fenced >= self.attempt
    }
}
