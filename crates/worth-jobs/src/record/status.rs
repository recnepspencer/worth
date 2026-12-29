//! Where a job and any staged intake stand, and a job's content-derived identity.
use worth_query_decl::WorthBinaryValue;
use worth_query_host::{BranchId, CommitId, Derivation, Domain, Value};

use crate::{Error, WorthJob};

/// A job's identity: the digest of its branch, kind and its encoded input, as an
/// effect's idempotency key digests its payload.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, WorthBinaryValue)]
#[worth(namespace = "worth.jobs.job_id")]
pub struct JobId([u8; 32]);

impl JobId {
    /// The id for `input` without attachments. With attachments, use the
    /// id returned by [`crate::enqueue_with_inputs`].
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

    pub(crate) fn bind(self, inputs: &[worth_query_host::EffectInput]) -> Self {
        if inputs.is_empty() {
            return self;
        }
        Self(
            Derivation::new(Domain::Effect)
                .fixed(b"worth.jobs.inputs\0")
                .fixed(&self.0)
                .fixed(&worth_query_host::EffectInput::digest(inputs))
                .finish(),
        )
    }

    /// Persist these bytes to recover the same job, including its input bindings.
    pub const fn to_bytes(self) -> [u8; 32] {
        self.0
    }

    /// Restores an identifier from [`Self::to_bytes`]. This grants no authority
    /// and does not establish that the job exists in a particular home.
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// The key of the job's record.
    pub(crate) fn key(self) -> Result<[Value; 1], Error> {
        Ok([Value::Bytes(worth_value::InlineBytes::try_new(
            self.0.to_vec(),
        )?)])
    }
}

/// Explicit terminal and waiting states of a staged job's intake branch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IntakeDisposition {
    /// The result waits on its intake branch to be merged into the origin
    /// or rejected.
    Waiting,
    /// The intake was merged into the origin at `merge_commit` and closed
    /// atomically; `intake_id` is retained for idempotent worker retries.
    Landed {
        intake_id: BranchId,
        merge_commit: CommitId,
    },
    /// The intake was rejected and deleted without modifying the origin;
    /// `intake_id` is retained for idempotent worker retries.
    Rejected { intake_id: BranchId },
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
    /// Attempt `attempt`'s staged intake reached a terminal disposition
    /// (`Landed` or `Rejected`).
    IntakeSettled {
        attempt: u64,
        disposition: IntakeDisposition,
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

impl JobStatus {
    /// The intake disposition of a staged job (`Waiting`, `Landed`, or `Rejected`),
    /// or `None` for non-staged jobs.
    pub fn intake_disposition(&self) -> Option<IntakeDisposition> {
        match *self {
            Self::Quarantined { .. } => Some(IntakeDisposition::Waiting),
            Self::IntakeSettled { disposition, .. } => Some(disposition),
            Self::Pending
            | Self::Running { .. }
            | Self::Cancelling { .. }
            | Self::Cancelled { .. }
            | Self::Completed { .. }
            | Self::RefusedAuthority { .. }
            | Self::DeadLettered { .. } => None,
        }
    }
}
