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

/// One job, as the home keeps it. List it among the program's records.
#[derive(Clone, Debug, Eq, PartialEq, WorthRecord)]
#[worth(record = "worth.jobs.run", key(job))]
pub struct JobRun {
    job: InlineBytes<32>,
    origin: u64,
    ordinal: u64,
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
    Running { attempt: u64 },
    /// Attempt `attempt`'s result landed on the origin.
    Completed { attempt: u64 },
    /// Attempt `attempt`'s result landed on intake branch `branch`, where
    /// it waits to be merged into the origin or rejected.
    Quarantined { attempt: u64, branch: BranchId },
    /// The origin or dispatch was withdrawn, or authority failed. No result landed.
    RefusedAuthority { attempt: u64 },
    /// Every attempt or question allowed was spent; inspect `effect_id`
    /// in the home's dead letters.
    DeadLettered { effect_id: u64 },
}

/// What one live attempt is checked against.
pub(crate) struct Attempt {
    pub generation: u64,
    pub expires_at: Timestamp,
}

impl JobRun {
    pub(crate) fn pending<J: WorthJob>(
        job: JobId,
        (origin, ordinal): (BranchId, u64),
        input: &[u8],
        authority: JobAuthority,
        lease: u64,
        max_attempts: u32,
    ) -> Result<Self, Error> {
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
        matches!(self.state, COMPLETED | REFUSED | DEAD)
    }

    /// Refuses unless `attempt` holds the job's live, unfenced lease.
    pub(crate) fn require_live(&self, attempt: &Attempt) -> Result<(), Error> {
        if self.is_ended() {
            return Err(Error::JobEnded);
        }
        let live = self.state == RUNNING
            && self.attempt == attempt.generation
            && self.fenced < attempt.generation
            && self.expires_at == attempt.expires_at;
        live.then_some(()).ok_or(Error::StaleAttempt)
    }

    /// Whether `attempt`'s result is the one that landed.
    pub(crate) fn completed_by(&self, attempt: &Attempt) -> bool {
        self.state == COMPLETED
            && self.attempt == attempt.generation
            && self.expires_at == attempt.expires_at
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
            COMPLETED | REFUSED | DEAD => Probed::Ended,
            RUNNING if self.attempt == generation && now < self.expires_at => Probed::Live,
            RUNNING if self.attempt == generation => {
                self.fenced = self.fenced.max(generation);
                Probed::Closed
            }
            RUNNING if self.attempt > generation => Probed::Live,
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

    /// Whether the result that landed has digest `result`.
    pub(crate) fn landed(&self, result: [u8; 32]) -> bool {
        self.result
            .as_ref()
            .is_some_and(|landed| landed.as_bytes() == result)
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
            RUNNING => JobStatus::Running {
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
    Live,
    /// No lease through the probed generation can land any more.
    Closed,
}

fn entity(bytes: &[u8]) -> Result<EntityId, Error> {
    let bytes: [u8; EntityId::WIRE_BYTES] = bytes.try_into().map_err(|_| Error::UnknownJob)?;
    Ok(EntityId::from_le_bytes(bytes))
}

pub(crate) fn encode_target(target: GrantTarget) -> Vec<u8> {
    let (tag, body) = match target {
        GrantTarget::Entity(entity) => (0, entity.to_le_bytes()),
        GrantTarget::Scope(scope) => (1, word(scope.get())),
        GrantTarget::Branch(branch) => (2, word(branch.get())),
    };
    [&[tag][..], &body].concat()
}

fn word(value: u64) -> [u8; 16] {
    let mut bytes = [0; 16];
    for (slot, byte) in bytes.iter_mut().zip(value.to_le_bytes()) {
        *slot = byte;
    }
    bytes
}

pub(crate) fn decode_target(bytes: &[u8]) -> Result<GrantTarget, Error> {
    let Some((&tag, body)) = bytes.split_first() else {
        return Err(Error::UnknownJob);
    };
    let low = || -> Result<u64, Error> {
        let low: [u8; 8] = body
            .get(..8)
            .and_then(|b| b.try_into().ok())
            .ok_or(Error::UnknownJob)?;
        Ok(u64::from_le_bytes(low))
    };
    Ok(match tag {
        0 => GrantTarget::Entity(entity(body)?),
        1 => GrantTarget::Scope(ScopeKey::__from_raw_storage(low()?)),
        2 => GrantTarget::Branch(BranchId::new(low()?)),
        _ => return Err(Error::UnknownJob),
    })
}
