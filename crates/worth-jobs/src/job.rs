//! The typed contract of one kind of external work: what the worker is
//! given, what it returns, which declared action admits the result, for
//! which purpose and on whose authority.
use std::time::Duration;

use worth_query_decl::{WorthAction, WorthBinaryValue};
use worth_query_host::{EntityId, GrantTarget, PrincipalId, PurposeId, Timestamp};

use crate::Error;

/// Fraction of the current attempt completed, in hundredths of a percent.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "worth.jobs.progress")]
pub struct JobProgress {
    pub basis_points: u64,
}

/// Hard ceiling on a single binary request, before the lease envelope.
pub const MAX_UPLOAD_BYTES: usize = 64 << 20;
/// Maximum completion descriptor and HTTP completion body.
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
    /// Total time per attempt, including renewals. Never more than a day.
    const MAX_RUNTIME: Duration = Duration::from_secs(12 * 3600);
    /// Input attachments are opt-in. The ledger accepts at most 64.
    const MAX_INPUT_BLOBS: usize = 0;
    const MAX_INPUT_BLOB_BYTES: u64 = 64 << 20;
    const MAX_INPUT_BYTES: u64 = 64 << 20;
    const MAX_DOWNLOAD_CHUNK_BYTES: usize = 1 << 20;
    /// Per-upload limit. Zero disables uploads.
    const MAX_BLOB_CHUNK_BYTES: usize = 0;
    /// Attempt-wide ticket budget, including in-flight uploads. At most 256.
    const MAX_STAGED_BLOBS: usize = 16;
    /// Attempt-wide payload budget, including in-flight uploads.
    const MAX_STAGED_BYTES: u64 = 64 * 1024 * 1024;
    /// What the worker is given. It identifies the job: two jobs of one
    /// kind on one branch with equal inputs and attachment versions are the same job.
    type Input: WorthBinaryValue + Clone + Send + 'static;
    /// What the worker returns.
    type Output: WorthBinaryValue + Send + 'static;
    /// The declared action that admits a result.
    type Admit: WorthAction;
}

/// Host bounds apply equally to enqueue, local uploads and mounted lanes.
#[derive(Clone, Copy)]
pub(crate) struct UploadLimits {
    pub chunk: usize,
    pub count: u64,
    pub bytes: u64,
}

impl UploadLimits {
    pub(crate) fn of<J: WorthJob>() -> Result<Self, Error> {
        if J::MAX_STAGED_BLOBS > 256 || J::MAX_BLOB_CHUNK_BYTES > MAX_UPLOAD_BYTES {
            return Err(Error::InvalidConfig);
        }
        Ok(Self {
            chunk: J::MAX_BLOB_CHUNK_BYTES,
            count: u64::try_from(J::MAX_STAGED_BLOBS).map_err(|_| Error::InvalidConfig)?,
            bytes: J::MAX_STAGED_BYTES,
        })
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

impl JobOptions {
    /// The lease in microseconds, once the options are in range.
    pub(crate) fn lease_micros(&self) -> Result<u64, Error> {
        let micros = Timestamp::whole_micros(self.timeout).map_err(|_| Error::InvalidConfig)?;
        if micros == 0 || self.timeout > MAX_JOB_TIMEOUT || self.max_attempts == 0 {
            return Err(Error::InvalidConfig);
        }
        Ok(micros)
    }
}
