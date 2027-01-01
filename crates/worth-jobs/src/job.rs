//! The typed contract of one kind of external work: the answer it supplies,
//! where its value lands, for which purpose and on whose authority.
use std::time::Duration;

use worth_query_decl::lowering::{WorthAnswer, WorthRow};
use worth_query_decl::{EntityId, PurposeId, Timestamp, WorthBinaryValue, WorthProgram};
use worth_query_host::GrantTarget;

use crate::{Error, JobAnswered};

/// Fraction of the current attempt completed, in hundredths of a percent.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "worth.jobs.progress")]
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
/// It is asked a question of `Answer` and returns that answer's value: the
/// worker is given the question's output and writes nothing else. Its
/// dispatch is an ordinary effect sent to `(DESTINATION, OPERATION)`, so
/// the program lists `JobDispatch<Self>` in its `effects`, and
/// `HomeBuilder::admit_answer`
/// registers the check its value passes before it lands.
// v2-guard: law-trait
pub trait WorthJob: 'static {
    const DESTINATION: u64;
    const OPERATION: u64;
    const PURPOSE: PurposeId;
    const ADMISSION: AdmissionMode;
    /// Limits for this kind's attempts, shared by local and remote workers.
    const LIMITS: JobLimits = JobLimits::DEFAULT;
    /// The answer row whose value a worker supplies, declared
    /// `#[worth(answer = job)]`.
    type Answer: WorthAnswer<Supplier = JobAnswered>;
}

/// What a worker of kind `J` returns.
pub type ValueOf<J> = <<J as WorthJob>::Answer as WorthAnswer>::Value;

/// Logical limits signed into each lease. Transport slots and wire bytes
/// (including the directory) are separately bounded by JobLimits.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "worth.jobs.family_limits")]
pub struct FamilyLimits {
    pub max_parts: u64,
    pub max_part_bytes: u64,
    pub max_bytes: u64,
}

impl FamilyLimits {
    /// The v1 directory fits below the 16 KiB spill boundary, including
    /// the count, column framing and digest. Each entry occupies 48 bytes.
    pub const MAX_PARTS: u64 = (16 * 1024 - 64) / 48;

    pub(crate) fn valid(self) -> bool {
        (1..=Self::MAX_PARTS).contains(&self.max_parts)
            && (1..=4 << 20).contains(&self.max_part_bytes)
            && (1..=1 << 30).contains(&self.max_bytes)
    }
}

/// Attempt budgets including in-flight uploads and lease renewals.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug)]
pub struct JobLimits {
    pub max_runtime: Duration,
    pub max_timeout: Duration,
    pub max_completion_bytes: usize,
    pub max_staged_blobs: u64,
    pub max_staged_bytes: u64,
    /// The largest single upload.
    pub max_upload_bytes: usize,
    /// Required for an answer that comes in parts: every upload is then a packed
    /// v1 directory plus payloads. Without it nothing may be uploaded.
    pub family: Option<FamilyLimits>,
}

impl JobLimits {
    pub const DEFAULT: Self = Self {
        max_runtime: Duration::from_secs(12 * 3600),
        max_timeout: MAX_JOB_TIMEOUT,
        max_completion_bytes: MAX_COMPLETION_BYTES,
        max_staged_blobs: 16,
        max_staged_bytes: 64 << 20,
        max_upload_bytes: MAX_UPLOAD_BYTES,
        family: None,
    };

    /// The limits of kind `J` in program `P`. Every door a job passes reads
    /// them here: its dispatch, its worker, its uploads and its completion.
    /// Refused when malformed, or when `P` declares parts of `J`'s answer
    /// and the kind sets no [`Self::family`] to receive them under.
    pub fn of<P: WorthProgram, J: WorthJob>() -> Result<Self, Error> {
        let limits = J::LIMITS;
        let answer = <J::Answer as WorthRow>::ROW_NAME;
        let parts = P::PARTS
            .entities
            .iter()
            .any(|entity| entity.part_of() == Some(answer));
        if !crate::kernel::parts_limited(parts, limits.family.is_some()) {
            return Err(Error::InvalidConfig);
        }
        if limits
            .family
            .is_some_and(|f| !f.valid() || limits.max_staged_blobs == 0)
            || !(1..=MAX_UPLOAD_BYTES).contains(&limits.max_upload_bytes)
            || limits.max_staged_blobs > 256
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

    /// The largest upload this kind accepts; none for a value without parts.
    pub(crate) fn upload_bytes(self) -> usize {
        self.family.map_or(0, |_| self.max_upload_bytes)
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
/// admission, against the home's clock, never frozen at dispatch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JobAuthority {
    /// A workload principal acting on its own grants.
    Workload(EntityId),
    /// `agent` acting through grant `grant` on `target`, which another
    /// principal delegated to it. The admission's commit refuses unless the
    /// grant stands for the agent and the job's purpose until it seals, so
    /// a revocation, a lapse or a deactivation anywhere in its chain before
    /// then refuses it, whatever other right the agent holds.
    Delegated {
        agent: EntityId,
        grant: EntityId,
        target: GrantTarget,
    },
}

impl JobAuthority {
    /// The principal the admission acts as.
    pub fn agent(&self) -> EntityId {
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
    /// No result lands at or after this instant on the home's clock, whatever
    /// the queueing, renewals or retries. A result that landed before keeps
    /// its ordinary standing and review.
    pub deadline: Option<Timestamp>,
}
