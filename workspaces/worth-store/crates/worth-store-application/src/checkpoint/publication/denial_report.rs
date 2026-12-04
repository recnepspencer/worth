use std::{error::Error, fmt};
use worth_execution::report::{DenialClass, Disposition, ReportCode, Reportable, RetryHint};

use super::{ApplicationHomeCheckpointDenial as Denial, ApplicationHomeReclamationFailure};

impl Denial {
    fn report_cause(&self) -> Option<&dyn Reportable> {
        match self {
            Self::Execution(cause)
            | Self::Reclamation {
                cause: ApplicationHomeReclamationFailure::Execution(cause),
                ..
            } => Some(cause),
            Self::BranchCustody(cause) => Some(cause.as_ref()),
            Self::World(cause) => Some(cause),
            Self::WorldReadmission(cause) => Some(cause),
            Self::Payload(worth_execution::ExecutionRequestArrayDenial::Request(cause)) => {
                Some(cause)
            }
            Self::Payload(worth_execution::ExecutionRequestArrayDenial::Allocation(cause)) => {
                Some(cause)
            }
            _ => None,
        }
    }
}

impl Reportable for Denial {
    fn denial_class(&self) -> DenialClass {
        if let Some(cause) = self.report_cause() {
            return cause.denial_class();
        }
        match self {
            Self::Deadline(_) => DenialClass::DeadlineElapsed,
            Self::SizeLimit => DenialClass::Exhausted,
            Self::DiscardUnresolved | Self::RecoveryRequired(_) => DenialClass::Indeterminate,
            Self::CoverageAheadOfJournal | Self::JournalDescriptionMismatch => DenialClass::Defect,
            _ => DenialClass::Unavailable,
        }
    }

    fn disposition(&self) -> Disposition {
        if let Some(cause) = self.report_cause() {
            return cause.disposition();
        }
        match self {
            Self::ReadSourceBusy | Self::DiscardInProgress => {
                Disposition::Retry(RetryHint::AfterBackoff)
            }
            Self::Deadline(_) | Self::SizeLimit | Self::DerivedStateDiscarded => Disposition::Final,
            _ => Disposition::Escalate,
        }
    }

    fn report_code(&self) -> ReportCode {
        ReportCode::new("store.home.checkpoint").expect("static report code")
    }

    fn diagnostic_summary(&self) -> &'static str {
        match self {
            Self::Reclamation { .. } => {
                "The directory Home checkpoint completed and reclamation failed."
            }
            _ => "The directory Home checkpoint was refused.",
        }
    }
}

impl fmt::Display for Denial {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.diagnostic_summary())
    }
}

impl Error for Denial {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.report_cause().map(|cause| cause as &dyn Error)
    }
}
