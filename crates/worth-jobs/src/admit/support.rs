use worth_id::Domain;
use worth_query_decl::lowering::Derivation;
use worth_query_decl::EntityRef;
use worth_query_host::{BranchId, RefusalKind, Stamp};

use crate::record::Attempt;
use crate::{Error, JobAuthority, JobDispatch, JobId, JobLeaseToken, WorthJob};

/// A result that landed.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct JobAdmission {
    pub job: JobId,
    pub origin: BranchId,
    pub attempt: u64,
    /// The admission commit's stamp; `None` when this call found the same
    /// attempt's same result already landed and landed nothing new.
    pub stamp: Option<Stamp>,
    /// The intake branch a staged result landed on; `None` on the origin.
    pub intake: Option<BranchId>,
}

/// What the checks before an admission found.
pub(super) enum Gate {
    /// The attempt may land its result on the job's authority.
    Open(Attempt, JobAuthority),
    /// The attempt's same result already landed, on the origin or an intake.
    Landed(Attempt, Option<BranchId>),
}

/// What one admission commit is fenced on.
pub(crate) struct Fence<'a, J: WorthJob> {
    pub token: &'a JobLeaseToken,
    pub attempt: &'a Attempt,
    pub authority: JobAuthority,
    /// The result's digest.
    pub digest: [u8; 32],
    /// The question the effect ledger dispatched.
    pub message: &'a JobDispatch<J>,
    pub row: EntityRef<J::Answer>,
}

/// Whether `error` says the caller may not enter a branch, or that it is
/// gone, rather than that the home could not tell.
pub(super) fn denies_entry(error: &worth_query_host::Error) -> bool {
    matches!(error.kind(), RefusalKind::Authz | RefusalKind::NotFound)
}

pub(super) fn output_digest(encoded: &[u8], limit: usize) -> Result<[u8; 32], Error> {
    if encoded.len() > limit {
        return Err(Error::BodyTooLarge);
    }
    Ok(Derivation::new(Domain::Effect)
        .fixed(b"worth.jobs.result\0")
        .fixed(encoded)
        .finish())
}

pub(crate) fn answer(
    token: &JobLeaseToken,
    attempt: &Attempt,
    stamp: Option<Stamp>,
    intake: Option<BranchId>,
) -> JobAdmission {
    JobAdmission {
        job: token.job(),
        origin: token.origin(),
        attempt: attempt.generation,
        stamp,
        intake,
    }
}
