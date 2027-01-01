//! Where a job and any staged intake stand, and the identity of its asking row.
use worth_id::Domain;
use worth_query_decl::lowering::Derivation;
use worth_query_decl::{EntityId, InlineBytes, WorthKey};
use worth_query_host::{BranchId, CommitId};

use crate::{Error, WorthJob};

/// A job's identity binds the origin, its kind and the answer row it was
/// asked through, so asking again is always another job.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(name = "worth.jobs.job_id", version=1, life=owner)]
pub struct JobId([u8; 32]);

impl JobId {
    pub(crate) fn for_row<J: WorthJob>(branch: BranchId, row: EntityId) -> Self {
        let (branch, destination, operation, row) = worth_query_ops::job_identity(
            branch.get(),
            J::DESTINATION,
            J::OPERATION,
            row.to_le_bytes(),
        );
        Self(
            Derivation::new(Domain::Effect)
                .fixed(b"worth.jobs.job\0")
                .u64(branch)
                .u64(destination)
                .u64(operation)
                .fixed(&row)
                .finish(),
        )
    }

    /// Persist these bytes to recover the same job.
    pub const fn to_bytes(self) -> [u8; 32] {
        self.0
    }

    /// Restores an identifier from [`Self::to_bytes`]. This grants no authority
    /// and does not establish that the job exists in a particular home.
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// The typed key of the job's record.
    pub(crate) fn key(self) -> Result<InlineBytes<32>, Error> {
        Ok(InlineBytes::new(self.0)?)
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
    /// Dispatched; no attempt has been issued a lease.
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
    /// The dispatch deadline passed. Zero attempts means no lease was issued.
    DeadlinePassed {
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
    /// The answer's check refused attempt `attempt`'s value, for the reason
    /// [`JobHost::refusal`](crate::JobHost::refusal) tells. No result landed.
    AnswerRefused {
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
            | Self::DeadlinePassed { .. }
            | Self::Completed { .. }
            | Self::RefusedAuthority { .. }
            | Self::AnswerRefused { .. }
            | Self::DeadLettered { .. } => None,
        }
    }
}
