//! Live stage values stay private until their real group publication completes.
use super::*;
use std::sync::Mutex;
pub struct RetainedAuthoredStageResult<R> {
    pub result: R,
    pub identity: ApplicationEditStageIdentity,
    pub receipt: Option<WorthQueryApplicationCommitReceipt>,
}
/// Request-local custody changed by the typed executor on each attempt.
pub enum AuthoredStageRun<R, D> {
    Candidate(RetainedAuthoredStageResult<R>),
    DomainDenied {
        identity: ApplicationEditStageIdentity,
        denial: D,
    },
    ExecutionDenied(AuthoredStageExecutionDenial),
}

pub type AuthoredStageRunSlot<R, D> = Arc<Mutex<Option<AuthoredStageRun<R, D>>>>;

/// Original non-domain execution refusal, with its stage and interruption posture.
#[derive(Debug)]
pub enum AuthoredStageExecutionCause {
    Cancelled,
    DeadlineExceeded,
    Handler(HandlerExecutionDenial),
    Request(MutationHandlerExecutionDenial),
}
#[derive(Debug)]
pub struct AuthoredStageExecutionDenial {
    pub identity: ApplicationEditStageIdentity,
    pub binding: &'static str,
    pub cause: AuthoredStageExecutionCause,
}

worth_query_admission::query_denial_report!(
    AuthoredStageExecutionCause, "query.edit.execution", "An authored stage was refused during execution.",
    match {
        Self::Cancelled => (Cancelled),
        Self::DeadlineExceeded => (DeadlineElapsed),
        Self::Handler(cause) => (Defect; cause),
        Self::Request(cause) => (from cause),
    }
);
worth_query_admission::query_denial_report!(AuthoredStageExecutionDenial, forwarding cause);
