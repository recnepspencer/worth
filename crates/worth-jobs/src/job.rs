//! The typed contract of one kind of external work: what the worker is
//! given, what it returns, which declared action admits the result, for
//! which purpose and on whose authority.
use std::time::Duration;

use worth_query_decl::{WorthAction, WorthBinaryValue};
use worth_query_host::{
    Derivation, Domain, EntityId, GrantTarget, PrincipalId, PurposeId, StagedBlobId, Timestamp,
};
use worth_value::encode_column;

use crate::Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "worth.jobs.blob")]
pub struct JobBlob {
    handle: [u8; 32],
}

impl JobBlob {
    pub(crate) fn of(ticket: StagedBlobId) -> Result<Self, Error> {
        Ok(Self {
            handle: Derivation::new(Domain::Effect)
                .fixed(b"worth.jobs.upload\0")
                .fixed(encode_column(&ticket)?.as_bytes())
                .finish(),
        })
    }
}

/// Only the tickets registered by this attempt, read by the admitting draft.
pub struct JobBlobs(pub(crate) Vec<StagedBlobId>);

impl JobBlobs {
    /// Resolve a worker descriptor for this draft's `attach_blob`.
    pub fn resolve(&self, blob: JobBlob) -> Result<StagedBlobId, Error> {
        for &ticket in &self.0 {
            if JobBlob::of(ticket)? == blob {
                return Ok(ticket);
            }
        }
        Err(Error::LeaseRefused)
    }
}

/// Fraction of the current attempt completed, in hundredths of a percent.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "worth.jobs.progress")]
pub struct JobProgress {
    pub basis_points: u64,
}

/// Hard ceiling on a single binary request, before the lease envelope.
pub const MAX_UPLOAD_BYTES: usize = 64 << 20;
/// Hard ceiling for the encoded output alone, before HTTP framing.
pub const MAX_COMPLETION_BYTES: usize = 1 << 20;

/// Maximum time from issue or a heartbeat to the next expiry.
pub const MAX_JOB_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// One kind of work done outside the home and admitted back into it.
///
/// Its dispatch is an ordinary effect sent to `(DESTINATION, OPERATION)`,
/// so the program lists `JobDispatch<Self>` in its `effects`. Its
/// result lands only through `Admit`, run as the job's agent for
/// `PURPOSE`. `Admit` declares `writes(worth_jobs::JobRun)`: the same commit
/// marks the job completed.
// v2-guard: law-trait
pub trait WorthJob: 'static {
    const DESTINATION: u64;
    const OPERATION: u64;
    const PURPOSE: PurposeId;
    const ADMISSION: AdmissionMode;
    /// Limits for this kind's attempts, shared by local and remote workers.
    const LIMITS: JobLimits = JobLimits::DEFAULT;
    /// Input attachments are opt-in. The ledger accepts at most 64.
    const MAX_INPUT_BLOBS: usize = 0;
    const MAX_INPUT_BLOB_BYTES: u64 = 64 << 20;
    const MAX_INPUT_BYTES: u64 = 64 << 20;
    const MAX_DOWNLOAD_CHUNK_BYTES: usize = 1 << 20;
    /// Per-upload limit. Zero disables uploads.
    const MAX_BLOB_CHUNK_BYTES: usize = 0;
    /// What the worker is given. Equal questions may be asked independently.
    type Input: WorthBinaryValue + Clone + Send + 'static;
    /// What the worker returns.
    type Output: WorthBinaryValue + Send + 'static;
    /// The declared action that admits a result.
    type Admit: WorthAction;

    /// Pure structural validation under the attempt's budget. Inspect only
    /// the dispatched question, proposed value and this attempt's custody.
    fn admit_answer(
        _question: &Self::Input,
        _value: &Self::Output,
        _parts: &crate::JobBlobs,
        _work: &worth_query_host::Work,
    ) -> Result<(), Error> {
        Ok(())
    }
}

/// Attempt budgets including in-flight uploads and lease renewals.
/// Uploads still require the kind to opt in with `MAX_BLOB_CHUNK_BYTES`.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug)]
pub struct JobLimits {
    pub max_runtime: Duration,
    pub max_timeout: Duration,
    pub max_completion_bytes: usize,
    pub max_staged_blobs: u64,
    pub max_staged_bytes: u64,
}

impl JobLimits {
    pub const DEFAULT: Self = Self {
        max_runtime: Duration::from_secs(12 * 3600),
        max_timeout: MAX_JOB_TIMEOUT,
        max_completion_bytes: MAX_COMPLETION_BYTES,
        max_staged_blobs: 16,
        max_staged_bytes: 64 << 20,
    };

    pub fn of<J: WorthJob>() -> Result<Self, Error> {
        let limits = J::LIMITS;
        if J::MAX_INPUT_BLOBS > worth_query_host::EffectInput::LIMIT
            || J::MAX_DOWNLOAD_CHUNK_BYTES > MAX_UPLOAD_BYTES
            || (J::MAX_INPUT_BLOBS > 0 && J::MAX_DOWNLOAD_CHUNK_BYTES == 0)
            || limits.max_staged_blobs > 256
            || J::MAX_BLOB_CHUNK_BYTES > MAX_UPLOAD_BYTES
            || !(1..=MAX_COMPLETION_BYTES).contains(&limits.max_completion_bytes)
            || limits.max_timeout > MAX_JOB_TIMEOUT
            || limits.max_runtime > Duration::from_secs(24 * 3600)
            || [limits.max_runtime, limits.max_timeout]
                .into_iter()
                .any(|d| !matches!(Timestamp::whole_micros(d), Ok(1..)))
        {
            return Err(Error::InvalidConfig);
        }
        Ok(limits)
    }

    pub(crate) fn attempt(self, options: JobOptions) -> Result<(u64, u64), Error> {
        let micros = |d| Timestamp::whole_micros(d).map_err(|_| Error::InvalidConfig);
        let lease = micros(options.timeout)?;
        let runtime = micros(self.max_runtime)?;
        if lease == 0
            || options.timeout > self.max_timeout
            || lease > runtime
            || options.max_attempts == 0
        {
            return Err(Error::InvalidConfig);
        }
        Ok((lease, runtime))
    }
}

/// Where a job's result lands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdmissionMode {
    /// On the origin, in the admission commit.
    Direct,
    /// On an intake branch of its own, forked from the origin, landing on
    /// the origin only through a governed merge; see
    /// [`Intakes`](crate::Intakes).
    StagingBranch(StagingPolicy),
}

impl AdmissionMode {
    /// The staging policy of a staged mode, once well formed.
    pub(crate) fn staging(self) -> Result<Option<StagingPolicy>, Error> {
        match self {
            Self::Direct => Ok(None),
            Self::StagingBranch(policy) => policy.validate().map(|()| Some(policy)),
        }
    }
}

/// How staged results are kept apart from the origin: each lands on an
/// intake branch `<branch_prefix>/<id>`, at most `max_open_branches` of
/// which stand open at once; with `require_quorum`, the origin's protection
/// must demand an approver beyond the merging principal, and landing one
/// needs such an approval.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StagingPolicy {
    /// Intakes are listed by `<branch_prefix>/`, so give distinct
    /// policies of one home prefixes neither of which nests in the other.
    pub branch_prefix: &'static str,
    pub max_open_branches: u16,
    pub require_quorum: bool,
}

/// On whose authority a job's result is admitted. It is decided again at
/// admission, against the home's clock, never frozen at enqueue.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JobAuthority {
    /// A workload principal acting on its own grants.
    Workload(PrincipalId),
    /// `agent` acting through grant `grant` on `target`, which another
    /// principal delegated to it. The admission's commit refuses unless the
    /// grant stands for the agent and the job's purpose until it seals, so
    /// a revocation, a lapse or a deactivation anywhere in its chain before
    /// then refuses it, whatever other right the agent holds.
    Delegated {
        agent: PrincipalId,
        grant: EntityId,
        target: GrantTarget,
    },
}

impl JobAuthority {
    /// The principal the admission acts as.
    pub fn agent(&self) -> PrincipalId {
        match self {
            Self::Workload(agent) | Self::Delegated { agent, .. } => *agent,
        }
    }
}

/// How one job runs.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct JobOptions {
    pub authority: JobAuthority,
    /// How long each attempt's lease lasts on the home's clock.
    pub timeout: Duration,
    /// How many attempts may be issued before the job is dead-lettered.
    pub max_attempts: u32,
}
