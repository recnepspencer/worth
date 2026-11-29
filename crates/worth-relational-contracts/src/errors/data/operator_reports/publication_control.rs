//! Relational publication control reports preserve the exact pre-effect owner stop.
use super::*;
use crate::mvcc::publication::{
    companion::preflight_stop::CompanionPreflightStop,
    outcome::refusals::RelationalPublicationDeferred,
};
use crate::runtime::operation_control::interruption_event::{
    RelationalInterruptionEvent, RelationalOperationInterruption,
};
use worth_execution::report::RetryHint;

report!(RelationalOperationInterruption, stop => {
    let (class, message) = match stop {
        RelationalOperationInterruption::Cancelled => (DenialClass::Cancelled, "The operation was cancelled."),
        RelationalOperationInterruption::TimedOut => (DenialClass::DeadlineElapsed, "The operation deadline elapsed."),
    };
    (class, Disposition::Final, "relational.operation.interruption", message)
});
display_error!(RelationalOperationInterruption);

report!(RelationalInterruptionEvent, event => event.interruption().report_description());
display_error!(RelationalInterruptionEvent);

report!(CompanionPreflightStop, stop => {
    use CompanionPreflightStop as S;
    use DenialClass::*;
    use Disposition::*;
    let (class, disposition) = match stop {
        S::Execution(cause) => (cause.denial_class(), cause.disposition()),
        S::Interrupted(cause) => (cause.denial_class(), cause.disposition()),
        S::SelectedSourceMismatch | S::SelectedPositionUnavailable { .. } |
        S::RegistrationChanged | S::ManagedSourceChanged => (Conflict, Retry(RetryHint::AfterBasisAdvance)),
        S::TopologyPending | S::ManagedSourceNotPrepared => (Unavailable, Retry(RetryHint::AfterBackoff)),
        S::ForeignCell | S::WorkCounterOverflow | S::PreparationMemoryCounterOverflow => (Defect, Escalate),
    };
    (class, disposition, "relational.companion.preflight", "The publication companion stopped during preflight.")
});
display_error!(CompanionPreflightStop, value => value.diagnostic_summary(); value => match value {
    CompanionPreflightStop::Execution(cause) => Some(cause),
    CompanionPreflightStop::Interrupted(cause) => Some(cause),
    _ => None,
});

report!(RelationalPublicationDeferred, cause => {
    use RelationalPublicationDeferred as D;
    let (class, disposition) = match cause {
        D::CompanionPreflight(stop) => (stop.denial_class(), stop.disposition()),
        D::CompanionRebindRequired => (DenialClass::Conflict, Disposition::Retry(RetryHint::WithFreshAuthority)),
        D::CompanionRegistrationPending | D::PatchPositionReservationContended |
        D::RetentionBackpressure | D::CandidateCapacityExhausted { .. } |
        D::PublishedSnapshotCapacityExhausted { .. } =>
            (DenialClass::Unavailable, Disposition::Retry(RetryHint::AfterBackoff)),
    };
    (class, disposition, "relational.publication.deferred", "The publication was deferred.")
});
