//! A job's durable state: one keyed home record per job (never rewound by
//! branch undo, checkout or fork), written by dispatch, service attempts and admission.
use std::time::Duration;

use worth_query_decl::{InlineBytes, PlatformRecord, WorthRecord};
use worth_query_host::{
    BranchId, CommitId, Derivation, Domain, EffectQuestion, EntityId, GrantTarget, PrincipalId,
    PurposeId, ScopeKey, Timestamp,
};

use crate::{Error, JobAnswered, JobAuthority, WorthJob};

const PENDING: u64 = 0;
const RUNNING: u64 = 1;
const COMPLETED: u64 = 2;
const REFUSED: u64 = 3;
const CANCELLING: u64 = 5;
const CANCELLED: u64 = 6;

const INTAKE_WAITING: u64 = 0;
const INTAKE_LANDED: u64 = 1;
const INTAKE_REJECTED: u64 = 2;

mod control;
mod status;
pub(crate) mod uploads;
pub use status::{IntakeDisposition, JobId, JobStatus};

/// One job, as the home keeps it. List it among the program's records.
#[derive(Clone, Debug, Eq, PartialEq, WorthRecord)]
#[worth(record = "worth.jobs.run", key(job), access = "owned")]
pub struct JobRun {
    job: InlineBytes<32>,
    origin: u64,
    ordinal: u64,
    requester: InlineBytes<16>,
    requested_for: Option<u32>,
    answer_row: InlineBytes<16>,
    purpose: u32,
    runtime: u64,
    until: Timestamp,
    progress: u64,
    pub(crate) uploads: InlineBytes<65536>,
    staged_count: u64,
    staged_bytes: u64,
    staged_parts: u64,
    staged_payload: u64,
    destination: u64,
    operation: u64,
    /// The digest of the question's column.
    question: InlineBytes<32>,
    agent: InlineBytes<16>,
    grant: Option<InlineBytes<16>>,
    target: Option<InlineBytes<17>>,
    /// Each attempt's lease, in microseconds.
    lease: u64,
    state: u64,
    /// The claim generation of the latest attempt issued a lease.
    attempt: u64,
    effect: u64,
    /// When the latest attempt's lease expires on the home's clock.
    expires_at: Timestamp,
    /// No attempt at or below this generation may land.
    fenced: u64,
    /// The digest of the result that landed.
    result: Option<InlineBytes<32>>,
    /// Why the answer's check refused the value, in the answer's own type.
    refusal: Option<InlineBytes<65536>>,
    /// The intake branch a staged result landed on (retained across landing
    /// and rejection for idempotent worker retries).
    intake: Option<u64>,
    /// Where a staged intake stands (`Waiting`, `Landed`, or `Rejected`).
    intake_disposition: u64,
    /// The origin merge commit when the staged intake landed.
    merge_commit: Option<InlineBytes<32>>,
}

/// Only this crate writes the ledger and supplies its answers.
pub struct JobPermit(());
pub(crate) const PERMIT: JobPermit = JobPermit(());

pub(crate) fn answer_permit<P: worth_query_decl::Declares<worth_query_decl::Record, JobRun>>(
) -> Result<JobAnswered<P>, Error> {
    Ok(JobAnswered::from_ledger::<JobRun>(&PERMIT)?)
}

/// The jobs crate alone writes it, in the commits that dispatch and end a job.
impl PlatformRecord for JobRun {
    type Permit = JobPermit;
}

/// What one live attempt is checked against.
pub(crate) struct Attempt {
    pub generation: u64,
    pub expires_at: Timestamp,
}

/// Who asked, where, and the row the question lives in.
pub(crate) struct Origin {
    pub branch: BranchId,
    pub ordinal: u64,
    pub requester: PrincipalId,
    pub requested_for: Option<PurposeId>,
    pub row: EntityId,
}

fn question_digest(question: &[u8]) -> [u8; 32] {
    Derivation::new(Domain::Effect)
        .fixed(b"worth.jobs.question\0")
        .fixed(question)
        .finish()
}

impl JobRun {
    pub(crate) fn pending<J: WorthJob>(
        job: JobId,
        origin: Origin,
        question: &[u8],
        authority: JobAuthority,
        (lease, runtime): (u64, u64),
    ) -> Result<Self, Error> {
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
        })
    }

    /// Whether this record is of the job of kind `J` that was asked
    /// `question`, named `job` by its own answer row.
    pub(crate) fn matches_dispatch<J: WorthJob>(
        &self,
        job: JobId,
        question: &[u8],
    ) -> Result<bool, Error> {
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
    pub(crate) fn answer_row(&self) -> Result<EntityId, Error> {
        entity(self.answer_row.as_bytes())
    }

    /// What every publication of the job is fenced on, with its answer row.
    pub(crate) fn asked(
        &self,
        effect: u64,
        landing: bool,
    ) -> Result<(EffectQuestion, EntityId), Error> {
        let authority = self.authority()?;
        let delegation = match authority {
            JobAuthority::Delegated { target, grant, .. } => Some((target, grant)),
            JobAuthority::Workload(_) => None,
        };
        let question = EffectQuestion {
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

    pub(crate) fn origin(&self) -> BranchId {
        BranchId::new(self.origin)
    }

    pub(crate) fn ordinal(&self) -> u64 {
        self.ordinal
    }

    pub(crate) fn authority(&self) -> Result<JobAuthority, Error> {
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
    pub(crate) fn kind(&self) -> (u64, u64) {
        (self.destination, self.operation)
    }

    pub(crate) fn is_ended(&self) -> bool {
        matches!(self.state, COMPLETED | REFUSED | CANCELLED)
    }

    /// Refuses unless `attempt` holds the job's live, unfenced lease.
    pub(crate) fn require_live(&self, attempt: &Attempt) -> Result<(), Error> {
        self.validate_state()?;
        if worth_query_host::job_admission(
            false,
            true,
            true,
            true,
            !self.cancelling() && !self.is_ended(),
            true,
        ) == worth_query_host::JobDecision::JobEnded
        {
            return Err(Error::JobEnded);
        }
        self.require_attempt(attempt)
    }

    pub(crate) fn require_attempt(&self, attempt: &Attempt) -> Result<(), Error> {
        self.validate_state()?;
        if self.is_ended() {
            return Err(Error::JobEnded);
        }
        let live = matches!(self.state, RUNNING | CANCELLING)
            && self.attempt == attempt.generation
            && self.fenced < attempt.generation
            && self.expires_at == attempt.expires_at;
        live.then_some(()).ok_or(Error::StaleAttempt)
    }

    /// Only the same attempt and output may replay a completed job.
    pub(crate) fn replays(&self, attempt: &Attempt, digest: [u8; 32]) -> bool {
        self.state == COMPLETED
            && self.attempt == attempt.generation
            && self.expires_at == attempt.expires_at
            && self
                .result
                .as_ref()
                .is_some_and(|landed| landed.as_bytes() == digest)
    }

    /// Issues the lease of attempt `generation` of effect `effect`, until
    /// `expires_at`; `None` when no attempt is owed.
    pub(crate) fn issue(
        &mut self,
        generation: u64,
        effect: u64,
        now: Timestamp,
    ) -> Result<Issued, Error> {
        self.validate_state()?;
        if self.is_ended() {
            return Ok(Issued::Ended);
        }
        if self.state == CANCELLING {
            self.state = CANCELLED;
            return Ok(Issued::Ended);
        }
        self.progress = 0;
        self.until = now
            .checked_add_whole_micros(Duration::from_micros(self.runtime))
            .map_err(|_| Error::InvalidConfig)?;
        self.effect = effect;
        let lease = Duration::from_micros(self.lease);
        self.expires_at = now
            .checked_add_whole_micros(lease)
            .map_err(|_| Error::InvalidConfig)?;
        self.state = RUNNING;
        self.attempt = generation;
        Ok(Issued::Lease(self.expires_at))
    }

    /// How a probe through `generation` at `now` answers, fencing that
    /// generation first when its lease has expired.
    pub(crate) fn probe(&mut self, generation: u64, now: Timestamp) -> Result<Probed, Error> {
        Ok(match self.state {
            COMPLETED | REFUSED | CANCELLED => Probed::Ended,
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
                Probed::Closed
            }
            RUNNING if self.attempt > generation => Probed::Live(self.expires_at),
            PENDING | RUNNING => Probed::Closed,
            _ => return Err(Error::Corrupt),
        })
    }

    /// Ends the job with the result whose digest is `result`, landed on
    /// the origin or on intake branch `intake`.
    pub(crate) fn complete(
        &mut self,
        result: [u8; 32],
        intake: Option<BranchId>,
    ) -> Result<(), Error> {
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
    pub(crate) fn intake(&self) -> Option<BranchId> {
        (self.state == COMPLETED)
            .then_some(self.intake)
            .flatten()
            .map(BranchId::new)
    }

    /// The intake branch only while it still waits for review.
    pub(crate) fn waiting_intake(&self) -> Option<BranchId> {
        match self.state {
            COMPLETED if self.intake_disposition == INTAKE_WAITING => {
                self.intake.map(BranchId::new)
            }
            _ => None,
        }
    }

    /// Where intake `branch` stands. A code no build writes, or a landing
    /// without its commit, is corrupt, never still waiting.
    fn disposition(&self, branch: BranchId) -> Result<IntakeDisposition, Error> {
        let landed = (self.merge_commit.as_ref()).and_then(|b| b.as_bytes().try_into().ok());
        match (self.intake_disposition, landed) {
            (INTAKE_WAITING, _) => Ok(IntakeDisposition::Waiting),
            (INTAKE_LANDED, Some(commit)) => Ok(IntakeDisposition::Landed {
                intake_id: branch,
                merge_commit: CommitId::from_bytes(commit),
            }),
            (INTAKE_REJECTED, _) => Ok(IntakeDisposition::Rejected { intake_id: branch }),
            _ => Err(Error::Corrupt),
        }
    }

    /// Records the terminal disposition of a staged job's intake while
    /// retaining `intake` for idempotent worker retries.
    pub(crate) fn settle_intake(&mut self, disposition: IntakeDisposition) -> Result<(), Error> {
        match disposition {
            IntakeDisposition::Waiting => {
                self.intake_disposition = INTAKE_WAITING;
                self.merge_commit = None;
            }
            IntakeDisposition::Landed {
                intake_id,
                merge_commit,
            } => {
                self.intake = Some(intake_id.get());
                self.intake_disposition = INTAKE_LANDED;
                self.merge_commit = Some(InlineBytes::new(merge_commit.to_bytes())?);
            }
            IntakeDisposition::Rejected { intake_id } => {
                self.intake = Some(intake_id.get());
                self.intake_disposition = INTAKE_REJECTED;
                self.merge_commit = None;
            }
        }
        Ok(())
    }

    pub(crate) fn refuse(&mut self) {
        self.state = REFUSED;
    }

    /// Ends the job because its value was wrong, for the typed `reason`.
    pub(crate) fn refuse_value(&mut self, reason: &[u8]) -> Result<(), Error> {
        self.refusal = Some(InlineBytes::new(reason)?);
        self.refuse();
        Ok(())
    }

    /// The typed reason the job's value was refused for, as its column.
    pub(crate) fn refusal(&self) -> Option<&[u8]> {
        self.refusal.as_ref().map(InlineBytes::as_bytes)
    }

    pub(crate) fn effect(&self) -> u64 {
        self.effect
    }

    pub(crate) fn status(&self) -> Result<JobStatus, Error> {
        Ok(match self.state {
            PENDING => JobStatus::Pending,
            CANCELLING => JobStatus::Cancelling {
                attempt: self.attempt,
            },
            CANCELLED => JobStatus::Cancelled {
                attempt: self.attempt,
            },
            RUNNING => JobStatus::Running {
                progress: crate::JobProgress {
                    basis_points: self.progress,
                },
                attempt: self.attempt,
            },
            COMPLETED => match self.intake() {
                Some(branch) => match self.disposition(branch)? {
                    IntakeDisposition::Waiting => JobStatus::Quarantined {
                        attempt: self.attempt,
                        branch,
                    },
                    disposition @ (IntakeDisposition::Landed { .. }
                    | IntakeDisposition::Rejected { .. }) => JobStatus::IntakeSettled {
                        attempt: self.attempt,
                        disposition,
                    },
                },
                None => JobStatus::Completed {
                    attempt: self.attempt,
                },
            },
            REFUSED if self.refusal.is_some() => JobStatus::AnswerRefused {
                attempt: self.attempt,
            },
            REFUSED => JobStatus::RefusedAuthority {
                attempt: self.attempt,
            },
            _ => return Err(Error::Corrupt),
        })
    }
}

/// What issuing an attempt came to.
pub(crate) enum Issued {
    Lease(Timestamp),
    Ended,
}

/// What a probe of an issued attempt found.
pub(crate) enum Probed {
    /// The job ended: its result landed or was refused.
    Ended,
    /// The attempt still holds an unexpired lease.
    Live(Timestamp),
    /// No lease through the probed generation can land any more.
    Closed,
}

mod target;
use target::entity;
pub(crate) use target::{decode_target, encode_target};
