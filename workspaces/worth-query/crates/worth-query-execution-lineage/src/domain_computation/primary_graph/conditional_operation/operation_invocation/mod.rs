//! Pure temporal invocation failure types.

use super::super::domain_refusal::WorthQueryDomainRefusal;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryTemporalInvocationFailureKind {
    ProjectionRejected,
    InvocationRejected,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryTemporalInvocationFailure {
    kind: WorthQueryTemporalInvocationFailureKind,
    detail: InvocationFailureDetail,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum InvocationFailureDetail {
    Framework(String),
    Domain(WorthQueryDomainRefusal),
}

impl WorthQueryTemporalInvocationFailure {
    pub fn new(kind: WorthQueryTemporalInvocationFailureKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: InvocationFailureDetail::Framework(detail.into()),
        }
    }

    pub fn domain_refused(
        kind: WorthQueryTemporalInvocationFailureKind,
        refusal: WorthQueryDomainRefusal,
    ) -> Self {
        Self {
            kind,
            detail: InvocationFailureDetail::Domain(refusal),
        }
    }

    pub fn kind(&self) -> WorthQueryTemporalInvocationFailureKind {
        self.kind
    }

    pub fn detail(&self) -> &str {
        match &self.detail {
            InvocationFailureDetail::Framework(detail) => detail,
            InvocationFailureDetail::Domain(refusal) => refusal.message(),
        }
    }

    /// The application-authored code and message, if the callback supplied them.
    pub fn domain_refusal(&self) -> Option<&WorthQueryDomainRefusal> {
        match &self.detail {
            InvocationFailureDetail::Domain(refusal) => Some(refusal),
            InvocationFailureDetail::Framework(_) => None,
        }
    }
}
