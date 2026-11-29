use std::{error::Error, fmt};
use worth_execution::report::{DenialClass, Disposition, ReportCode, Reportable, RetryHint};

use super::{
    physical_admission::{ApplicationHomePhysicalRefusal, ApplicationHomePhysicalRefusalKind},
    ApplicationHomeOpenRefusal,
};

impl ApplicationHomeOpenRefusal {
    fn report_cause(&self) -> Option<&dyn Reportable> {
        match self {
            Self::Execution(cause) => Some(cause),
            Self::Physical(cause) => Some(cause),
            Self::World(cause) => Some(cause),
            Self::SignalAttachment(cause) => Some(cause.as_ref()),
            _ => None,
        }
    }
}

impl Reportable for ApplicationHomeOpenRefusal {
    fn denial_class(&self) -> DenialClass {
        self.report_cause()
            .map_or(DenialClass::Unavailable, Reportable::denial_class)
    }

    fn disposition(&self) -> Disposition {
        self.report_cause()
            .map_or(Disposition::Escalate, Reportable::disposition)
    }

    fn report_code(&self) -> ReportCode {
        self.report_cause().map_or_else(
            || ReportCode::new("store.home.open").expect("static report code"),
            Reportable::report_code,
        )
    }

    fn diagnostic_summary(&self) -> &'static str {
        self.report_cause().map_or(
            "The directory Home could not open.",
            Reportable::diagnostic_summary,
        )
    }
}

impl fmt::Display for ApplicationHomeOpenRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.diagnostic_summary())
    }
}

impl Error for ApplicationHomeOpenRefusal {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.report_cause().map(|cause| cause as &dyn Error)
    }
}

impl Reportable for ApplicationHomePhysicalRefusal {
    fn denial_class(&self) -> DenialClass {
        use ApplicationHomePhysicalRefusalKind as Kind;
        match self.kind() {
            Kind::MutationOwnerContended => DenialClass::Conflict,
            Kind::UnsupportedRootSchema { .. } => DenialClass::InvalidInput,
            Kind::DiscardPending | Kind::PhysicalStep => DenialClass::Unavailable,
        }
    }

    fn disposition(&self) -> Disposition {
        use ApplicationHomePhysicalRefusalKind as Kind;
        match self.kind() {
            Kind::MutationOwnerContended => Disposition::Retry(RetryHint::AfterBackoff),
            Kind::UnsupportedRootSchema { .. } | Kind::DiscardPending | Kind::PhysicalStep => {
                Disposition::Escalate
            }
        }
    }

    fn report_code(&self) -> ReportCode {
        ReportCode::new("store.home.physical_open").expect("static report code")
    }

    fn diagnostic_summary(&self) -> &'static str {
        "The Home storage could not be opened."
    }
}

impl fmt::Display for ApplicationHomePhysicalRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.diagnostic_summary())
    }
}

impl Error for ApplicationHomePhysicalRefusal {}
