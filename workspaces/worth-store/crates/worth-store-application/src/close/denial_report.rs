use std::{error::Error, fmt};
use worth_execution::report::{DenialClass, Disposition, ReportCode, Reportable, RetryHint};

use super::ApplicationHomeCloseDenial as Denial;

enum CloseReport<'a> {
    Cause(&'a dyn Reportable),
    Local(DenialClass, Disposition),
}

impl Denial {
    fn report_origin(&self) -> CloseReport<'_> {
        use CloseReport::{Cause, Local};
        match self {
            Self::Bridge(cause) => Cause(cause),
            Self::Execution(cause) => Cause(cause),
            Self::World(cause) => Cause(cause),
            Self::WorldOwnerRetirement(cause) => Cause(cause),
            Self::WorldCheckpointOrigin(cause) => Cause(cause),
            Self::WorldResultSnapshot(cause) => Cause(cause),
            Self::CheckpointSettlement(cause) => Cause(cause),
            Self::ForeignCheckpointOperation => {
                Local(DenialClass::Authorization, Disposition::Reauthorize)
            }
            Self::UnsupportedHomeMaintenance => {
                Local(DenialClass::InvalidInput, Disposition::CorrectInput)
            }
            Self::WorldCompositionRetained | Self::PhysicalCustodyRetained(_) => Local(
                DenialClass::Unavailable,
                Disposition::Retry(RetryHint::AfterBackoff),
            ),
            Self::PhysicalCustodyPhaseMismatch => Local(DenialClass::Defect, Disposition::Escalate),
            Self::PhysicalCloseFailed(_)
            | Self::PhysicalInspectionRequired
            | Self::CheckpointRecoveryRequired(_) => {
                Local(DenialClass::Indeterminate, Disposition::Escalate)
            }
            Self::PhysicalCloseStartFailed { .. }
            | Self::Relational(_)
            | Self::SignalInitialSource(_) => {
                Local(DenialClass::Unavailable, Disposition::Escalate)
            }
        }
    }
}

impl Reportable for Denial {
    fn denial_class(&self) -> DenialClass {
        match self.report_origin() {
            CloseReport::Cause(cause) => cause.denial_class(),
            CloseReport::Local(class, _) => class,
        }
    }

    fn disposition(&self) -> Disposition {
        match self.report_origin() {
            CloseReport::Cause(cause) => cause.disposition(),
            CloseReport::Local(_, disposition) => disposition,
        }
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
        match self.report_origin() {
            CloseReport::Cause(cause) => Some(cause),
            CloseReport::Local(..) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use worth_execution::report::{DiagnosticDetail, ReportProjection};
    use worth_runtime_bridge::facade::BridgeHomeRetirementDenial;

    #[test]
    fn bridge_close_refusal_reports_the_owner_without_panicking() {
        let denial = Denial::Bridge(BridgeHomeRetirementDenial::ForeignOwner);
        let report = denial.to_operator_report(DiagnosticDetail::Redacted);
        assert_eq!(report.denial_class(), DenialClass::Authorization);
        assert_eq!(report.disposition(), Disposition::Reauthorize);
        assert_eq!(denial.to_string(), "The directory Home could not close.");
        assert!(matches!(
            denial
                .source()
                .unwrap()
                .downcast_ref::<BridgeHomeRetirementDenial>(),
            Some(BridgeHomeRetirementDenial::ForeignOwner)
        ));
    }
}
