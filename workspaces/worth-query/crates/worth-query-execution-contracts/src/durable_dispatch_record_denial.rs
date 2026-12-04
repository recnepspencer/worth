//! Pure durable dispatch record denial enum.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryDurableDispatchRecordDenial {
    AttemptAwaitingObservation,
    RequestStopped,
    PublicationUnresolved,
    PublicationNoEffect,
    JournalRefused,
}

use worth_execution::report::{Disposition::Retry, RetryHint};

worth_query_admission::query_denial_report!(
    WorthQueryDurableDispatchRecordDenial,
    "query.dispatch.attempt_record", "The physical dispatch attempt was not recorded.",
    match {
        Self::AttemptAwaitingObservation | Self::RequestStopped | Self::PublicationNoEffect =>
            (Unavailable, Retry(RetryHint::AfterBackoff)),
        Self::PublicationUnresolved => (Indeterminate),
        Self::JournalRefused => (Unavailable, worth_execution::report::Disposition::Escalate),
    }
);
