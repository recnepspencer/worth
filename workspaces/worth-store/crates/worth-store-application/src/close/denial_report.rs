use std::{error::Error, fmt};
use worth_execution::report::{DenialClass, Disposition, ReportCode, Reportable, RetryHint};

use super::ApplicationHomeCloseDenial as Denial;

impl Denial {
    fn report_cause(&self) -> Option<&dyn Reportable> {
        match self {
            Self::Execution(cause) => Some(cause),
            Self::World(cause) => Some(cause),
            Self::WorldOwnerRetirement(cause) => Some(cause),
            Self::WorldCheckpointOrigin(cause) => Some(cause),
            Self::WorldResultSnapshot(cause) => Some(cause),
            Self::CheckpointSettlement(cause) => Some(cause),
            _ => None,
        }
    }

    fn posture(&self) -> (DenialClass, Disposition) {
        if let Some(cause) = self.report_cause() {
            return (cause.denial_class(), cause.disposition());
        }
        match self {
            Self::ForeignCheckpointOperation => {
                (DenialClass::Authorization, Disposition::Reauthorize)
            }
            Self::UnsupportedHomeMaintenance => {
                (DenialClass::InvalidInput, Disposition::CorrectInput)
            }
            Self::WorldCompositionRetained | Self::PhysicalCustodyRetained(_) => (
                DenialClass::Unavailable,
                Disposition::Retry(RetryHint::AfterBackoff),
            ),
            Self::PhysicalCustodyPhaseMismatch => (DenialClass::Defect, Disposition::Escalate),
            Self::PhysicalCloseFailed(_)
            | Self::PhysicalInspectionRequired
            | Self::CheckpointRecoveryRequired(_) => {
                (DenialClass::Indeterminate, Disposition::Escalate)
            }
            Self::PhysicalCloseStartFailed { .. }
            | Self::Relational(_)
            | Self::CheckpointSettlement(_)
            | Self::SignalInitialSource(_) => (DenialClass::Unavailable, Disposition::Escalate),
            _ => unreachable!("reported above"),
        }
    }
}

impl Reportable for Denial {
    fn denial_class(&self) -> DenialClass {
        self.posture().0
    }

    fn disposition(&self) -> Disposition {
        self.posture().1
    }

    fn report_code(&self) -> ReportCode {
        ReportCode::new("store.home.close").expect("static report code")
    }

    fn diagnostic_summary(&self) -> &'static str {
        "The directory Home could not close."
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
