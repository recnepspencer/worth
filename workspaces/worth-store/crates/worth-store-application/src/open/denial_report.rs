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
            Self::Checkpoint(cause) => Some(cause),
            Self::Bridge(cause) => Some(cause),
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
            Kind::UnsupportedRootSchema { .. } | Kind::RelocatedStoreRoot => {
                DenialClass::InvalidInput
            }
            Kind::DiscardPending | Kind::PhysicalStep => DenialClass::Unavailable,
        }
    }

    fn disposition(&self) -> Disposition {
        use ApplicationHomePhysicalRefusalKind as Kind;
        match self.kind() {
            Kind::MutationOwnerContended => Disposition::Retry(RetryHint::AfterBackoff),
            Kind::UnsupportedRootSchema { .. }
            | Kind::RelocatedStoreRoot
            | Kind::DiscardPending
            | Kind::PhysicalStep => Disposition::Escalate,
        }
    }

    fn report_code(&self) -> ReportCode {
        let code = match self.kind() {
            ApplicationHomePhysicalRefusalKind::RelocatedStoreRoot => "store.home.relocated_root",
            _ => "store.home.physical_open",
        };
        ReportCode::new(code).expect("static report code")
    }

    fn diagnostic_summary(&self) -> &'static str {
        match self.kind() {
            ApplicationHomePhysicalRefusalKind::RelocatedStoreRoot => {
                "The Home was copied to a different physical directory."
            }
            _ => "The Home storage could not be opened.",
        }
    }
}

impl fmt::Display for ApplicationHomePhysicalRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.diagnostic_summary())
    }
}

impl Error for ApplicationHomePhysicalRefusal {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.recovery_failure().map(|refusal| refusal as &dyn Error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ApplicationHomeCheckpointDenial as Checkpoint;
    use worth_execution::{MapKernelStop, WorkCeilingDenial};
    use worth_runtime_bridge::facade::{BridgeBuildError, BridgeBuildErrorKind};

    #[test]
    fn checkpoint_open_refusal_retains_the_cancelled_source_chain() {
        let denial = ApplicationHomeOpenRefusal::Checkpoint(Checkpoint::Execution(
            WorkCeilingDenial::Stopped(MapKernelStop::Cancelled),
        ));
        assert_eq!(denial.denial_class(), DenialClass::Cancelled);
        let source = denial.source().unwrap();
        assert!(source.is::<Checkpoint>());
        assert!(matches!(
            source.source().unwrap().downcast_ref::<WorkCeilingDenial>(),
            Some(WorkCeilingDenial::Stopped(MapKernelStop::Cancelled))
        ));
    }

    #[test]
    fn bridge_open_refusal_retains_its_source_and_redacts_the_message() {
        let private_detail = "private bridge source location";
        let denial = ApplicationHomeOpenRefusal::Bridge(BridgeBuildError::new(
            BridgeBuildErrorKind::MissingRelationalSource,
            private_detail,
        ));
        assert!(denial.source().unwrap().is::<BridgeBuildError>());
        assert_eq!(
            denial.report_code().as_str(),
            "bridge.build.missing_relational_source"
        );
        assert!(!denial.to_string().contains(private_detail));
    }
}
