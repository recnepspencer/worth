//! A job's durable state: one keyed home record per job (never rewound by
//! branch undo, checkout or fork), written by dispatch, service attempts and admission.
use std::time::Duration;

use worth_id::Domain;
use worth_query_decl::lowering::Derivation;
use worth_query_decl::{EntityId, InlineBytes, PurposeId, ScopeKey, Timestamp};
use worth_query_host::{BranchId, GrantTarget};
use worth_query_ops::EffectQuestion;

use crate::{Error, JobAuthority, JobOptions, WorthJob};

const PENDING: u64 = 0;
const RUNNING: u64 = 1;
const COMPLETED: u64 = 2;
const REFUSED: u64 = 3;
const CANCELLING: u64 = 5;
const CANCELLED: u64 = 6;
const EXPIRED: u64 = 7;

const INTAKE_WAITING: u64 = 0;
const INTAKE_LANDED: u64 = 1;
const INTAKE_REJECTED: u64 = 2;

mod control;
pub(crate) use control::RunControl;
use uploads::RunUploads;
mod status;
pub(crate) mod uploads;
pub use status::{IntakeDisposition, JobId, JobStatus};

pub use worth_query_decl::lowering::JobRun;

/// What one live attempt is checked against.
pub(crate) struct Attempt {
    pub generation: u64,
    pub expires_at: Timestamp,
}

/// Who asked, where, and the row the question lives in.
pub(crate) struct Origin {
    pub branch: BranchId,
    pub ordinal: u64,
    pub requester: EntityId,
    pub requested_for: Option<PurposeId>,
    pub row: EntityId,
    pub subject: EntityId,
    pub evidence: [u8; 32],
}

// A configured deadline is representable and necessarily earlier than an
// overflowing sum. Without one, preserve the ordinary configuration error.
fn requested_end(
    now: Timestamp,
    micros: u64,
    deadline: Option<Timestamp>,
) -> Result<Timestamp, Error> {
    now.checked_add_whole_micros(Duration::from_micros(micros))
        .or(deadline.ok_or(Error::InvalidConfig))
}

fn question_digest(question: &[u8]) -> [u8; 32] {
    Derivation::new(Domain::Effect)
        .fixed(b"worth.jobs.question\0")
        .fixed(question)
        .finish()
}

pub(crate) trait RunState: Sized {
    fn pending<J: WorthJob>(
        job: JobId,
        origin: Origin,
        question: &[u8],
        options: JobOptions,
        limits: (u64, u64),
    ) -> Result<Self, Error>;
    fn matches_dispatch<J: WorthJob>(&self, job: JobId, question: &[u8]) -> Result<bool, Error>;
    fn answer_row(&self) -> Result<EntityId, Error>;
    fn asked(&self, effect: u64, landing: bool) -> Result<(EffectQuestion, EntityId), Error>;
    fn origin(&self) -> BranchId;
    fn ordinal(&self) -> u64;
    fn authority(&self) -> Result<JobAuthority, Error>;
    fn kind(&self) -> (u64, u64);
    fn is_ended(&self) -> bool;
    fn require_live(&self, attempt: &Attempt) -> Result<(), Error>;
    fn require_attempt(&self, attempt: &Attempt) -> Result<(), Error>;
    fn replays(&self, attempt: &Attempt, digest: [u8; 32]) -> bool;
    fn admit_result(
        &self,
        attempt: &Attempt,
        effect: u64,
        digest: [u8; 32],
    ) -> Result<Option<(EffectQuestion, EntityId)>, Error>;
    fn issue(&mut self, generation: u64, effect: u64, now: Timestamp) -> Result<Issued, Error>;
    fn probe(&mut self, generation: u64, now: Timestamp) -> Result<Probed, Error>;
    fn complete(&mut self, result: [u8; 32], intake: Option<BranchId>) -> Result<(), Error>;
    fn intake(&self) -> Option<BranchId>;
    fn waiting_intake(&self) -> Option<BranchId>;
    fn disposition(&self, branch: BranchId) -> Result<IntakeDisposition, Error>;
    fn settle_intake(&mut self, disposition: IntakeDisposition) -> Result<(), Error>;
    fn refuse(&mut self);
    fn refuse_value(&mut self, reason: &[u8]) -> Result<(), Error>;
    fn refusal(&self) -> Option<&[u8]>;
    fn effect(&self) -> u64;
    fn status(&self) -> Result<JobStatus, Error>;
}

impl RunState for JobRun {
    fn pending<J: WorthJob>(
        job: JobId,
        origin: Origin,
        question: &[u8],
        options: JobOptions,
        (lease, runtime): (u64, u64),
    ) -> Result<Self, Error> {
        let JobOptions {
            authority,
            deadline,
            ..
        } = options;
        let (grant, target) = match authority {
            JobAuthority::Workload(_) => (None, None),
            JobAuthority::Delegated { grant, target, .. } => (
                Some(InlineBytes::new(grant.to_le_bytes())?),
                Some(InlineBytes::new(encode_target(target))?),
            ),
        };
        Ok(Self {
            job: InlineBytes::new(job.to_bytes())?,
            origin: origin.branch.get(),
            ordinal: origin.ordinal,
            requested_for: origin.requested_for.map(|p| p.get()),
            answer_row: InlineBytes::new(origin.row.to_le_bytes())?,
            subject: InlineBytes::new(origin.subject.to_le_bytes())?,
            evidence: InlineBytes::new(origin.evidence)?,
            purpose: J::PURPOSE.get(),
            requester: InlineBytes::new(origin.requester.to_le_bytes())?,
            runtime,
            until: Timestamp::from_unix_micros(0),
            progress: 0,
            uploads: InlineBytes::new([])?,
            staged_count: 0,
            staged_bytes: 0,
            staged_parts: 0,
            staged_payload: 0,
            destination: J::DESTINATION,
            operation: J::OPERATION,
            question: InlineBytes::new(question_digest(question))?,
            agent: InlineBytes::new(authority.agent().to_le_bytes())?,
            grant,
            target,
            lease,
            state: PENDING,
            attempt: 0,
            effect: 0,
            expires_at: Timestamp::from_unix_micros(0),
            fenced: 0,
            result: None,
            refusal: None,
            intake: None,
            intake_disposition: INTAKE_WAITING,
            merge_commit: None,
            deadline,
        })
    }

    /// Whether this record is of the job of kind `J` that was asked
    /// `question`, named `job` by its own answer row.
    fn matches_dispatch<J: WorthJob>(&self, job: JobId, question: &[u8]) -> Result<bool, Error> {
        let runtime =
            Timestamp::whole_micros(J::LIMITS.max_runtime).map_err(|_| Error::InvalidConfig)?;
        Ok(self.kind() == (J::DESTINATION, J::OPERATION)
            && self.runtime == runtime
            && self.job.as_bytes() == job.to_bytes()
            && self.purpose == J::PURPOSE.get()
            && self.question.as_bytes() == question_digest(question)
            && job == JobId::for_row::<J>(self.origin(), self.answer_row()?))
    }

    /// The answer row the job was asked to supply.
    fn answer_row(&self) -> Result<EntityId, Error> {
        entity(self.answer_row.as_bytes())
    }

    /// What every publication of the job is fenced on, with its answer row.
    fn asked(&self, effect: u64, landing: bool) -> Result<(EffectQuestion, EntityId), Error> {
        let authority = self.authority()?;
        let delegation = match authority {
            JobAuthority::Delegated { target, grant, .. } => Some((target, grant)),
            JobAuthority::Workload(_) => None,
        };
        let question = EffectQuestion {
            subject: entity(self.subject.as_bytes())?,
            digest: self
                .evidence
                .as_bytes()
                .try_into()
                .map_err(|_| Error::Corrupt)?,
            effect,
            origin: self.origin(),
            kind: self.kind(),
            agent: authority.agent(),
            purpose: PurposeId::new(self.purpose),
            requester: self.requester()?,
            requested_for: self.requested_for.map(PurposeId::new),
            delegation,
            transport_until: (!landing).then_some(self.expires_at.min(self.until)),
        };
        Ok((question, self.answer_row()?))
    }

    fn origin(&self) -> BranchId {
        BranchId::new(self.origin)
    }

    fn ordinal(&self) -> u64 {
        self.ordinal
    }

    fn authority(&self) -> Result<JobAuthority, Error> {
        let agent = entity(self.agent.as_bytes())?;
        Ok(match (&self.grant, &self.target) {
            (Some(grant), Some(target)) => JobAuthority::Delegated {
                agent,
                grant: entity(grant.as_bytes())?,
                target: decode_target(target.as_bytes())?,
            },
            (None, None) => JobAuthority::Workload(agent),
            (Some(_), None) | (None, Some(_)) => return Err(Error::Corrupt),
        })
    }

    /// The `(destination, operation)` of the job's kind.
    fn kind(&self) -> (u64, u64) {
        (self.destination, self.operation)
    }

    fn is_ended(&self) -> bool {
        matches!(self.state, COMPLETED | REFUSED | CANCELLED | EXPIRED)
    }

    /// Refuses unless `attempt` holds the job's live, unfenced lease.
    fn require_live(&self, attempt: &Attempt) -> Result<(), Error> {
        self.validate_state()?;
        if worth_query_ops::job_admission(
            false,
            true,
            true,
            true,
            !self.cancelling() && !self.is_ended(),
            true,
        ) == worth_query_ops::JobDecision::JobEnded
        {
            return Err(Error::JobEnded);
        }
        self.require_attempt(attempt)
    }

    fn require_attempt(&self, attempt: &Attempt) -> Result<(), Error> {
        self.validate_state()?;
        if self.is_ended() {
            return Err(Error::JobEnded);
        }
        let live = matches!(self.state, RUNNING | CANCELLING)
            && worth_query_ops::job_attempt(
                self.attempt,
                self.fenced,
                attempt.generation,
                self.expires_at.unix_micros(),
                attempt.expires_at.unix_micros(),
            );
        live.then_some(()).ok_or(Error::StaleAttempt)
    }

    /// Only the same attempt and output may replay a completed job.
    fn replays(&self, attempt: &Attempt, digest: [u8; 32]) -> bool {
        self.state == COMPLETED
            && self.attempt == attempt.generation
            && self.expires_at == attempt.expires_at
            && self
                .result
                .as_ref()
                .is_some_and(|landed| landed.as_bytes() == digest)
    }

    /// Single admission decision shared by direct and quarantined commits:
    /// validates the record, returns `Ok(None)` when `attempt` replays an
    /// identical landed `digest`, otherwise requires a live attempt and
    /// returns the asked `(question, row)` to fence in the transaction.
    fn admit_result(
        &self,
        attempt: &Attempt,
        effect: u64,
        digest: [u8; 32],
    ) -> Result<Option<(EffectQuestion, EntityId)>, Error> {
        self.validate_state()?;
        if self.replays(attempt, digest) {
            return Ok(None);
        }
        self.require_live(attempt)?;
        Ok(Some(self.asked(effect, false)?))
    }

    /// Issues the lease of attempt `generation` of effect `effect`, until
    /// `expires_at`; `Ended` when no attempt is owed.
    fn issue(&mut self, generation: u64, effect: u64, now: Timestamp) -> Result<Issued, Error> {
        self.validate_state()?;
        if self.is_ended() {
            return Ok(Issued::Ended);
        }
        if self.state == CANCELLING {
            self.state = CANCELLED;
            return Ok(Issued::Ended);
        }
        let runtime_end = requested_end(now, self.runtime, self.deadline)?;
        let Some(end) = crate::kernel::attempt_end(
            now.unix_micros(),
            runtime_end.unix_micros(),
            self.deadline.map(Timestamp::unix_micros),
        ) else {
            self.state = EXPIRED;
            return Ok(Issued::Ended);
        };
        let asked = requested_end(now, self.lease, self.deadline)?;
        self.until = Timestamp::from_unix_micros(end);
        self.expires_at = Timestamp::from_unix_micros(crate::kernel::lease_end(
            now.unix_micros(),
            asked.unix_micros(),
            end,
        ));
        self.progress = 0;
        self.effect = effect;
        self.state = RUNNING;
        self.attempt = generation;
        Ok(Issued::Lease(self.expires_at))
    }

    /// How a probe through `generation` at `now` answers, fencing that
    /// generation first when its lease has expired.
    fn probe(&mut self, generation: u64, now: Timestamp) -> Result<Probed, Error> {
        Ok(match self.state {
            COMPLETED | REFUSED | CANCELLED | EXPIRED => Probed::Ended,
            CANCELLING if now >= self.expires_at => {
                self.state = CANCELLED;
                Probed::Ended
            }
            CANCELLING => Probed::Live(self.expires_at),
            RUNNING if self.attempt == generation && now < self.expires_at => {
                Probed::Live(self.expires_at)
            }
            RUNNING if self.attempt == generation => {
                self.fenced = self.fenced.max(generation);
                if self.deadline.is_some_and(|d| d.is_expired_at(now)) {
                    self.state = EXPIRED;
                    Probed::Ended
                } else {
                    Probed::Closed
                }
            }
            RUNNING if self.attempt > generation => Probed::Live(self.expires_at),
            PENDING | RUNNING => Probed::Closed,
            _ => return Err(Error::Corrupt),
        })
    }

    /// Ends the job with the result whose digest is `result`, landed on
    /// the origin or on intake branch `intake`.
    fn complete(&mut self, result: [u8; 32], intake: Option<BranchId>) -> Result<(), Error> {
        self.clear_uploads()?;
        self.result = Some(InlineBytes::new(result)?);
        self.intake = intake.map(BranchId::get);
        self.intake_disposition = INTAKE_WAITING;
        self.merge_commit = None;
        self.state = COMPLETED;
        Ok(())
    }

    /// The intake branch the job's result landed on, retained across landing
    /// and rejection for idempotent worker retries.
    fn intake(&self) -> Option<BranchId> {
        (self.state == COMPLETED)
            .then_some(self.intake)
            .flatten()
            .map(BranchId::new)
    }

    /// The intake branch only while it still waits for review.
    fn waiting_intake(&self) -> Option<BranchId> {
        match self.state {
            COMPLETED if self.intake_disposition == INTAKE_WAITING => {
                self.intake.map(BranchId::new)
            }
            _ => None,
        }
    }

    fn disposition(&self, branch: BranchId) -> Result<IntakeDisposition, Error> {
        state::disposition_inner(self, branch)
    }

    fn settle_intake(&mut self, disposition: IntakeDisposition) -> Result<(), Error> {
        state::settle_intake_inner(self, disposition)
    }

    fn refuse(&mut self) {
        self.state = REFUSED;
    }

    /// Ends the job because its value was wrong, for the typed `reason`.
    fn refuse_value(&mut self, reason: &[u8]) -> Result<(), Error> {
        self.refusal = Some(InlineBytes::new(reason)?);
        self.refuse();
        Ok(())
    }

    /// The typed reason the job's value was refused for, as its column.
    fn refusal(&self) -> Option<&[u8]> {
        self.refusal.as_ref().map(InlineBytes::as_bytes)
    }

    fn effect(&self) -> u64 {
        self.effect
    }

    fn status(&self) -> Result<JobStatus, Error> {
        state::status_inner(self, self.intake())
    }
}

mod state;
mod target;
pub(crate) use state::{Issued, Probed};
use target::entity;
pub(crate) use target::{decode_target, encode_target};
