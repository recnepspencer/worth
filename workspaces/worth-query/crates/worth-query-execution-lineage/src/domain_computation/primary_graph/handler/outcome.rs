//! Outcomes shared by handler-owned decision and candidate work.

use std::error::Error;
use worth_query_execution_contracts::facade::{
    WorthQueryApplicationAttemptDenial, WorthQueryApplicationUnobservedWrite,
};

use super::HandlerInterruption;
use crate::domain_computation::primary_graph::WorthQueryDomainRefusal;

/// Execution failure reported by handler-owned decision or candidate work.
#[derive(Debug)]
pub struct HandlerExecutionDenial {
    source: HandlerExecutionCause,
}

#[derive(Debug)]
enum HandlerExecutionCause {
    Attempt(Box<WorthQueryApplicationAttemptDenial>),
    Other(Box<dyn Error + Send + Sync>),
}

impl HandlerExecutionDenial {
    pub fn new(source: impl std::error::Error + Send + Sync + 'static) -> Self {
        Self {
            source: HandlerExecutionCause::Other(Box::new(source)),
        }
    }

    pub fn unobserved_write(&self) -> Option<&WorthQueryApplicationUnobservedWrite> {
        match &self.source {
            HandlerExecutionCause::Attempt(denial) => denial.unobserved_write(),
            HandlerExecutionCause::Other(_) => None,
        }
    }

    fn cause(&self) -> &(dyn Error + 'static) {
        match &self.source {
            HandlerExecutionCause::Attempt(source) => source.as_ref(),
            HandlerExecutionCause::Other(source) => source.as_ref(),
        }
    }

    /// Recovers an owning product's concrete handler denial without exposing
    /// that product type to Query.
    pub fn downcast<Denial>(self) -> Result<Denial, Self>
    where
        Denial: std::error::Error + Send + Sync + 'static,
    {
        let source: Box<dyn Error + Send + Sync> = match self.source {
            HandlerExecutionCause::Attempt(denial) if !is_application_attempt::<Denial>() => {
                return Err(Self { source: HandlerExecutionCause::Attempt(denial) });
            }
            HandlerExecutionCause::Attempt(denial) => denial,
            HandlerExecutionCause::Other(denial) => denial,
        };
        match source.downcast::<Denial>() {
            Ok(denial) => Ok(*denial),
            Err(source) => Err(Self { source: HandlerExecutionCause::Other(source) }),
        }
    }
}

fn is_application_attempt<Denial: 'static>() -> bool {
    std::any::TypeId::of::<Denial>() == std::any::TypeId::of::<WorthQueryApplicationAttemptDenial>()
}

impl From<WorthQueryApplicationAttemptDenial> for HandlerExecutionDenial {
    fn from(source: WorthQueryApplicationAttemptDenial) -> Self {
        Self { source: HandlerExecutionCause::Attempt(Box::new(source)) }
    }
}

impl std::fmt::Display for HandlerExecutionDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self.cause(), formatter)
    }
}

impl std::error::Error for HandlerExecutionDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.cause())
    }
}

/// Domain outcome of one handler phase, keeping request interruption distinct.
#[derive(Debug)]
pub enum HandlerResult<Value, Denial> {
    Completed(Value),
    DomainDenied(Denial),
    ExecutionDenied(HandlerExecutionDenial),
    Cancelled,
    DeadlineExceeded,
}

impl<Value, Denial> HandlerResult<Value, Denial>
where
    Denial: From<WorthQueryDomainRefusal>,
{
    /// Refuses with the application's bounded domain reason, for example
    /// `HandlerResult::domain_refusal("lot_expired", "Lot 7 expired on 3 May.")`.
    ///
    /// An inadmissible code or message is a handler defect, not a business
    /// refusal: it returns `ExecutionDenied` carrying the
    /// `WorthQueryDomainRefusalDenial`, never a truncated reason or a panic.
    pub fn domain_refusal(code: &str, message: &str) -> Self {
        match WorthQueryDomainRefusal::new(code, message) {
            Ok(refusal) => Self::DomainDenied(refusal.into()),
            Err(denial) => Self::ExecutionDenied(HandlerExecutionDenial::new(denial)),
        }
    }
}

impl<Value, Denial, Execution> From<Result<Value, Execution>> for HandlerResult<Value, Denial>
where
    Execution: Into<HandlerExecutionDenial>,
{
    fn from(result: Result<Value, Execution>) -> Self {
        match result {
            Ok(value) => Self::Completed(value),
            Err(denial) => Self::ExecutionDenied(denial.into()),
        }
    }
}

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
        Domain: From<WorthQueryDomainRefusal>,
    {
        match WorthQueryDomainRefusal::new(code, message) {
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
