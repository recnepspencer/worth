//! Typed failure propagation across handler-owned preparation and completion.

use super::{HandlerExecutionDenial, HandlerInterruption, HandlerResult};

/// A domain refusal retains its meaning; execution and request interruption
/// remain distinct through composition of handler work.
#[derive(Debug)]
pub enum HandlerFailure<Domain> {
    Domain(Domain),
    Execution(HandlerExecutionDenial),
    Interrupted(HandlerInterruption),
}

impl<Domain> HandlerFailure<Domain> {
    pub const fn cancelled() -> Self {
        Self::Interrupted(HandlerInterruption::Cancelled)
    }

    pub const fn deadline_exceeded() -> Self {
        Self::Interrupted(HandlerInterruption::DeadlineExceeded)
    }

    pub fn domain_refusal(code: &str, message: &str) -> Self
    where
        Domain: From<super::super::super::WorthQueryDomainRefusal>,
    {
        match super::super::super::WorthQueryDomainRefusal::new(code, message) {
            Ok(refusal) => Self::Domain(refusal.into()),
            Err(cause) => Self::Execution(HandlerExecutionDenial::new(cause)),
        }
    }

    /// Changes only domain meaning, preserving the original execution source
    /// and the request's interruption.
    pub fn map_domain<Next>(self, map: impl FnOnce(Domain) -> Next) -> HandlerFailure<Next> {
        match self {
            Self::Domain(domain) => HandlerFailure::Domain(map(domain)),
            Self::Execution(cause) => HandlerFailure::Execution(cause),
            Self::Interrupted(cause) => HandlerFailure::Interrupted(cause),
        }
    }
}

impl<Domain> From<HandlerExecutionDenial> for HandlerFailure<Domain> {
    fn from(cause: HandlerExecutionDenial) -> Self {
        Self::Execution(cause)
    }
}

impl<Domain> From<HandlerInterruption> for HandlerFailure<Domain> {
    fn from(cause: HandlerInterruption) -> Self {
        Self::Interrupted(cause)
    }
}

impl<Domain> From<std::convert::Infallible> for HandlerFailure<Domain> {
    fn from(cause: std::convert::Infallible) -> Self {
        match cause {}
    }
}

impl<Domain> From<super::super::super::application_attempt::WorthQueryApplicationAttemptDenial> for HandlerFailure<Domain> {
    fn from(cause: super::super::super::application_attempt::WorthQueryApplicationAttemptDenial) -> Self {
        Self::Execution(cause.into())
    }
}
impl<Domain> From<super::super::super::invariant_projection::WorthQueryInvariantProjectionTraversalDenial> for HandlerFailure<Domain> {
    fn from(cause: super::super::super::invariant_projection::WorthQueryInvariantProjectionTraversalDenial) -> Self {
        Self::Execution(cause.into())
    }
}

impl<Value, Domain> HandlerResult<Value, Domain> {
    pub fn from_result(result: Result<Value, HandlerFailure<Domain>>) -> Self {
        match result {
            Ok(value) => Self::Completed(value),
            Err(HandlerFailure::Domain(cause)) => Self::DomainDenied(cause),
            Err(HandlerFailure::Execution(cause)) => Self::ExecutionDenied(cause),
            Err(HandlerFailure::Interrupted(HandlerInterruption::Cancelled)) => Self::Cancelled,
            Err(HandlerFailure::Interrupted(HandlerInterruption::DeadlineExceeded)) => {
                Self::DeadlineExceeded
            }
        }
    }

    pub fn into_result(self) -> Result<Value, HandlerFailure<Domain>> {
        match self {
            Self::Completed(value) => Ok(value),
            Self::DomainDenied(cause) => Err(HandlerFailure::Domain(cause)),
            Self::ExecutionDenied(cause) => Err(HandlerFailure::Execution(cause)),
            Self::Cancelled => Err(HandlerFailure::Interrupted(HandlerInterruption::Cancelled)),
            Self::DeadlineExceeded => Err(HandlerFailure::Interrupted(
                HandlerInterruption::DeadlineExceeded,
            )),
        }
    }
}
