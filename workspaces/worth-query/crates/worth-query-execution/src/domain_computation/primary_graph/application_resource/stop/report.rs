//! Resource-action diagnostics at the owner of the retained causes.
use super::{
    CaptureStop, ResourceAdmissionDenial, ResourceCause, ResourceCausePort, ResourceStorageDenial,
};
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestInterruption as Control;

worth_query_admission::query_denial_report!(
    ResourceCause, "query.resource.cause", "The resource owner refused the action.",
    match {
        Self::Request(cause)
        | Self::Value(CaptureStop::Request(cause))
        | Self::Admission(ResourceAdmissionDenial::Request(cause)) => (from cause),
        Self::Control(Control::Cancelled)
        | Self::Admission(ResourceAdmissionDenial::RequestControl(Control::Cancelled)) => (Cancelled),
        Self::Control(Control::DeadlineExceeded)
        | Self::Admission(ResourceAdmissionDenial::RequestControl(Control::DeadlineExceeded)) => (DeadlineElapsed),
        Self::Advancement(cause) => (from cause),
        Self::Selection(cause) => (from cause),
        Self::Principal(cause) => (from cause),
        Self::Scope(cause) => (from cause),
        Self::ParameterCapture(cause) => (from cause),
        Self::Admission(ResourceAdmissionDenial::Authorization(cause)
            | ResourceAdmissionDenial::DisclosureAuthorization(cause)) => (from cause),
        Self::Bridge(cause) => (from cause),
        Self::Recovery(cause) => (from cause),
        denial if denial.kind() == super::WorthQueryResourceStopKind::StaleIncarnation => (Conflict),
        Self::Storage(ResourceStorageDenial::ExpiredOccurrence) => (NotFound),
        Self::Storage(ResourceStorageDenial::Busy) => (Conflict),
        Self::Storage(ResourceStorageDenial::LiveCapacity | ResourceStorageDenial::RowCapacity
            | ResourceStorageDenial::RetainedResultCapacity) => (Exhausted),
        Self::Unavailable | Self::Obligation(_) | Self::ScopeCapture(_) | Self::Admission(_)
        | Self::Storage(_) | Self::Value(_) | Self::Clock(_) | Self::Native(_)
        | Self::Revalidation(_) | Self::Managed(_) | Self::Completion(_)
        | Self::DeniedCompletion(_) | Self::Provider(_) | Self::Ingress(_) | Self::Scratch(_)
        | Self::Attempt(_) | Self::RecoveryHandoffRequired | Self::RecoveryAffinity(_)
        | Self::EffectTerminal(_) | Self::EffectOutbox(_) => (Unavailable),
    }
);

impl std::fmt::Debug for ResourceCause {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ResourceCause")
            .field("kind", &self.kind())
            .finish_non_exhaustive()
    }
}
