//! A job's durable state: one keyed home record per job, which no branch
//! undo, checkout or fork rewinds, so an undo after admission never lets a
//! result land again. The enqueue commit writes it with the dispatch
//! effect; the host's service writes each issued attempt and each fence;
//! the admission commit marks it completed with the result.
use std::time::Duration;

use worth_query_decl::{InlineBytes, WorthRecord};
use worth_query_host::{
    BranchId, Derivation, Domain, EntityId, GrantTarget, ScopeKey, Timestamp, Value,
};

use crate::{Error, JobAuthority, WorthJob};

const PENDING: u64 = 0;
const RUNNING: u64 = 1;
const COMPLETED: u64 = 2;
const REFUSED: u64 = 3;
const DEAD: u64 = 4;
const CANCELLING: u64 = 5;
const CANCELLED: u64 = 6;

mod control;
pub(crate) mod uploads;

/// One job, as the home keeps it. List it among the program's records.
#[derive(Clone, Debug, Eq, PartialEq, WorthRecord)]
#[worth(record = "worth.jobs.run", key(job), access = "owned")]
pub struct JobRun {
    job: InlineBytes<32>,
    origin: u64,
    ordinal: u64,
    requester: InlineBytes<16>,
    runtime: u64,
    until: Timestamp,
    progress: u64,
    pub(crate) uploads: InlineBytes<16384>,
    staged_count: u64,
    staged_bytes: u64,
    destination: u64,
    operation: u64,
    /// The digest of the encoded input.
    input: InlineBytes<32>,
    agent: InlineBytes<16>,
    grant: Option<InlineBytes<16>>,
    target: Option<InlineBytes<17>>,
    /// Each attempt's lease, in microseconds.
    lease: u64,
    max_attempts: u64,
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
    /// The intake branch a staged result landed on.
    intake: Option<u64>,
}

/// A job's identity: the digest of its branch, kind and its encoded input, as an
/// effect's idempotency key digests its payload.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct JobId([u8; 32]);

impl JobId {
    /// The id of the job of kind `J` with `input`.
    pub fn of<J: WorthJob>(branch: BranchId, input: &J::Input) -> Result<Self, Error> {
        let encoded = worth_value::encode_column(input)?;
        Ok(Self::of_encoded::<J>(branch, encoded.as_bytes()))
    }

    pub(crate) fn of_encoded<J: WorthJob>(branch: BranchId, input: &[u8]) -> Self {
        Self(
            Derivation::new(Domain::Effect)
                .fixed(b"worth.jobs.job\0")
                .u64(branch.get())
                .u64(J::DESTINATION)
                .u64(J::OPERATION)
                .fixed(input)
                .finish(),
        )
    }

    pub fn to_bytes(self) -> [u8; 32] {
        self.0
    }

    pub(crate) fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// The key of the job's record.
    pub(crate) fn key(self) -> Result<[Value; 1], Error> {
        Ok([Value::Bytes(worth_value::InlineBytes::try_new(
            self.0.to_vec(),
        )?)])
    }
}

/// Where a job stands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JobStatus {
    /// Enqueued; no attempt has been issued a lease.
    Pending,
    /// Attempt `attempt` holds the live lease.
    Running {
        attempt: u64,
        progress: crate::JobProgress,
    },
    /// No further writes or extensions. Waiting for acknowledgement or expiry.
    Cancelling {
        attempt: u64,
    },
    Cancelled {
        attempt: u64,
    },
    /// Attempt `attempt`'s result landed on the origin.
    Completed {
        attempt: u64,
    },
    /// Attempt `attempt`'s result landed on intake branch `branch`, where
    /// it waits to be merged into the origin or rejected.
    Quarantined {
        attempt: u64,
        branch: BranchId,
    },
    /// The origin or dispatch was withdrawn, or authority failed. No result landed.
    RefusedAuthority {
        attempt: u64,
    },
    /// Every attempt or question allowed was spent; inspect `effect_id`
    /// in the home's dead letters.
    DeadLettered {
        effect_id: u64,
    },
}

/// What one live attempt is checked against.
pub(crate) struct Attempt {
    pub generation: u64,
    pub expires_at: Timestamp,
}

impl JobRun {
    pub(crate) fn pending<J: WorthJob>(
        job: JobId,
        (origin, ordinal, requester): (BranchId, u64, EntityId),
        input: &[u8],
        authority: JobAuthority,
        lease: u64,
        max_attempts: u32,
    ) -> Result<Self, Error> {
        let runtime = Timestamp::whole_micros(J::MAX_RUNTIME).map_err(|_| Error::InvalidConfig)?;
        crate::job::UploadLimits::of::<J>()?;
        if runtime < lease || runtime > 86_400_000_000 {
            return Err(Error::InvalidConfig);
        }
        let digest = Derivation::new(Domain::Effect)
            .fixed(b"worth.jobs.input\0")
            .fixed(input)
            .finish();
        let (grant, target) = match authority {
            JobAuthority::Workload(_) => (None, None),
            JobAuthority::Delegated { grant, target, .. } => (
                Some(InlineBytes::new(grant.to_le_bytes())?),
                Some(InlineBytes::new(encode_target(target))?),
            ),
        };
        Ok(Self {
            job: InlineBytes::new(job.to_bytes())?,
            origin: origin.get(),
            ordinal,
            requester: InlineBytes::new(requester.to_le_bytes())?,
            runtime,
            until: Timestamp::from_unix_micros(0),
            progress: 0,
            uploads: InlineBytes::new([])?,
            staged_count: 0,
            staged_bytes: 0,
            destination: J::DESTINATION,
            operation: J::OPERATION,
            input: InlineBytes::new(digest)?,
            agent: InlineBytes::new(authority.agent().to_le_bytes())?,
            grant,
            target,
            lease,
            max_attempts: u64::from(max_attempts),
            state: PENDING,
            attempt: 0,
            effect: 0,
            expires_at: Timestamp::from_unix_micros(0),
            fenced: 0,
            result: None,
            intake: None,
        })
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
            _ => JobAuthority::Workload(agent),
        })
    }

    /// The `(destination, operation)` of the job's kind.
    pub(crate) fn kind(&self) -> (u64, u64) {
        (self.destination, self.operation)
    }

    pub(crate) fn is_ended(&self) -> bool {
        matches!(self.state, COMPLETED | REFUSED | DEAD | CANCELLED)
    }

    /// Refuses unless `attempt` holds the job's live, unfenced lease.
    pub(crate) fn require_live(&self, attempt: &Attempt) -> Result<(), Error> {
        if self.state == CANCELLING {
            return Err(Error::JobEnded);
        }
        self.require_attempt(attempt)
    }

    pub(crate) fn require_attempt(&self, attempt: &Attempt) -> Result<(), Error> {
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
        if generation > self.max_attempts {
            self.state = DEAD;
            return Ok(Issued::Exhausted);
        }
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
    pub(crate) fn probe(&mut self, generation: u64, now: Timestamp) -> Probed {
        match self.state {
            COMPLETED | REFUSED | DEAD | CANCELLED => Probed::Ended,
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
            _ => Probed::Closed,
        }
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
        self.state = COMPLETED;
        Ok(())
    }

    /// The intake branch the job's result landed on, if it was staged.
    pub(crate) fn intake(&self) -> Option<BranchId> {
        match self.state {
            COMPLETED => self.intake.map(BranchId::new),
            _ => None,
        }
    }

    pub(crate) fn refuse(&mut self) {
        self.state = REFUSED;
    }

    pub(crate) fn effect(&self) -> u64 {
        self.effect
    }

    pub(crate) fn status(&self) -> JobStatus {
        match self.state {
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
                Some(branch) => JobStatus::Quarantined {
                    attempt: self.attempt,
                    branch,
                },
                None => JobStatus::Completed {
                    attempt: self.attempt,
                },
            },
            REFUSED => JobStatus::RefusedAuthority {
                attempt: self.attempt,
            },
            _ => JobStatus::DeadLettered {
                effect_id: self.effect,
            },
        }
    }
}

/// What issuing an attempt came to.
pub(crate) enum Issued {
    Lease(Timestamp),
    Exhausted,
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
