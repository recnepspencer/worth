use std::{error::Error, fmt};

use super::QueryObligationDenial as Denial;
use worth_execution::report::{DenialClass, Disposition, ReportCode, Reportable, RetryHint};

impl Denial {
    fn report_posture(&self) -> (DenialClass, Disposition) {
        use DenialClass::*;
        use Disposition::{CorrectInput, Escalate, Final, Reauthorize, Retry};
        match self {
            Self::Execution(cause) => (cause.denial_class(), cause.disposition()),
            Self::StaleIncarnation => (Conflict, Retry(RetryHint::AfterBasisAdvance)),
            Self::ConditionalCleanupPending { .. }
            | Self::ManagedRunPending { .. }
            | Self::OwnedAsyncPending { .. }
            | Self::OwnedAsyncQueuePending { .. }
            | Self::PublicationPending
            | Self::OwnerUnavailable => (Unavailable, Retry(RetryHint::AfterBackoff)),
            Self::PublicationUnresolved | Self::CleanupReleaseUnrecorded { .. } => {
                (Indeterminate, Escalate)
            }
            Self::IdentityExhausted => (Exhausted, Final),
            Self::Storage(_) | Self::SupportUnavailable => (Unavailable, Escalate),
            Self::PublicationNoEffect => (Conflict, Final),
            Self::ForeignHome => (Authorization, Reauthorize),
            Self::UnsupportedVersion(_) => (InvalidInput, CorrectInput),
            _ => (Defect, Escalate),
        }
    }
}

impl Reportable for Denial {
    fn denial_class(&self) -> DenialClass {
        self.report_posture().0
    }

    fn disposition(&self) -> Disposition {
        self.report_posture().1
    }

    fn report_code(&self) -> ReportCode {
        ReportCode::new("query.obligation").expect("static report code")
    }

    fn diagnostic_summary(&self) -> &'static str {
        "The application obligation could not advance."
    }
}

impl fmt::Display for Denial {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.diagnostic_summary())
    }
}

impl Error for Denial {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Execution(cause) => Some(cause),
            _ => None,
        }
    }
}
