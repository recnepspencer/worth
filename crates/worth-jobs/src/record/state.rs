use worth_query_decl::InlineBytes;
use worth_query_host::{BranchId, CommitId};

use super::{
    Error, JobRun, CANCELLED, CANCELLING, COMPLETED, EXPIRED, INTAKE_LANDED, INTAKE_REJECTED,
    INTAKE_WAITING, PENDING, REFUSED, RUNNING,
};
use crate::{IntakeDisposition, JobStatus};

/// What issuing an attempt came to.
pub(crate) enum Issued {
    Lease(worth_query_decl::Timestamp),
    Ended,
}

/// What a probe of an issued attempt found.
pub(crate) enum Probed {
    /// The job ended and needs no further attempts.
    Ended,
    /// The attempt still holds an unexpired lease.
    Live(worth_query_decl::Timestamp),
    /// No lease through the probed generation can land any more.
    Closed,
}

/// Where intake `branch` stands. A code no build writes, or a landing
/// without its commit, is corrupt, never still waiting.
pub(super) fn disposition_inner(
    run: &JobRun,
    branch: BranchId,
) -> Result<IntakeDisposition, Error> {
    let landed = (run.merge_commit.as_ref()).and_then(|b| b.as_bytes().try_into().ok());
    match (run.intake_disposition, landed) {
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
pub(super) fn settle_intake_inner(
    run: &mut JobRun,
    disposition: IntakeDisposition,
) -> Result<(), Error> {
    match disposition {
        IntakeDisposition::Waiting => {
            run.intake_disposition = INTAKE_WAITING;
            run.merge_commit = None;
        }
        IntakeDisposition::Landed {
            intake_id,
            merge_commit,
        } => {
            run.intake = Some(intake_id.get());
            run.intake_disposition = INTAKE_LANDED;
            run.merge_commit = Some(InlineBytes::new(merge_commit.to_bytes())?);
        }
        IntakeDisposition::Rejected { intake_id } => {
            run.intake = Some(intake_id.get());
            run.intake_disposition = INTAKE_REJECTED;
            run.merge_commit = None;
        }
    }
    Ok(())
}

pub(super) fn status_inner(run: &JobRun, intake: Option<BranchId>) -> Result<JobStatus, Error> {
    Ok(match run.state {
        PENDING => JobStatus::Pending,
        CANCELLING => JobStatus::Cancelling {
            attempt: run.attempt,
        },
        CANCELLED => JobStatus::Cancelled {
            attempt: run.attempt,
        },
        EXPIRED => JobStatus::DeadlinePassed {
            attempt: run.attempt,
        },
        RUNNING => JobStatus::Running {
            progress: crate::JobProgress {
                basis_points: run.progress,
            },
            attempt: run.attempt,
        },
        COMPLETED => match intake {
            Some(branch) => match disposition_inner(run, branch)? {
                IntakeDisposition::Waiting => JobStatus::Quarantined {
                    attempt: run.attempt,
                    branch,
                },
                disposition @ (IntakeDisposition::Landed { .. }
                | IntakeDisposition::Rejected { .. }) => JobStatus::IntakeSettled {
                    attempt: run.attempt,
                    disposition,
                },
            },
            None => JobStatus::Completed {
                attempt: run.attempt,
            },
        },
        REFUSED if run.refusal.is_some() => JobStatus::AnswerRefused {
            attempt: run.attempt,
        },
        REFUSED => JobStatus::RefusedAuthority {
            attempt: run.attempt,
        },
        _ => return Err(Error::Corrupt),
    })
}
