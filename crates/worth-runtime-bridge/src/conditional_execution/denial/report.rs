use super::{BridgeConditionalDenial, BridgeConditionalDenialKind as Kind};
use crate::conditional_execution::BridgeSignalDenial;
use crate::snapshot::BridgeSnapshotReadErrorKind;
use std::{error::Error, fmt};
use worth_execution::report::{DenialClass, Disposition, ReportCode, Reportable};

const SUMMARY: &str = "Bridge refused the conditional operation.";

impl fmt::Display for BridgeConditionalDenial {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(SUMMARY)
    }
}

impl Error for BridgeConditionalDenial {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match &self.kind {
            Kind::SnapshotRead(cause) => Some(cause),
            kind => reportable_cause(kind).map(|cause| cause as &dyn Error),
        }
    }
}

impl Reportable for BridgeConditionalDenial {
    fn denial_class(&self) -> DenialClass {
        use DenialClass::*;
        if let Some(cause) = reportable_cause(&self.kind) {
            return cause.denial_class();
        }
        match &self.kind {
            Kind::ConditionalRetentionCapacity | Kind::ConditionalTargetReferenceExhausted => {
                Exhausted
            }
            Kind::ForeignSignalGraph
            | Kind::OperationAuthorityMismatch
            | Kind::GraphAuthorityMismatch => Authorization,
            Kind::StaleLowering
            | Kind::SignalNodeAlreadyBound
            | Kind::SnapshotMismatch
            | Kind::AttemptMismatch
            | Kind::ManagedWakeMismatch => Conflict,
            Kind::ConditionalRetentionClosed
            | Kind::ConditionalRetentionQuarantined
            | Kind::MissingSourceObservation
            | Kind::ManagedClockQuarantined => Unavailable,
            Kind::EmptyCorrespondenceSet
            | Kind::MixedSignalNodes
            | Kind::DeclarationLocationMismatch
            | Kind::DeclarationCorrespondenceMismatch
            | Kind::MissingConditionProvider
            | Kind::ExtraConditionProvider
            | Kind::MissingDependencyComparator
            | Kind::ExtraDependencyComparator
            | Kind::MissingOutputComparator
            | Kind::ExtraOutputComparator
            | Kind::MissingReuseComparator
            | Kind::ExtraReuseComparator
            | Kind::MissingTriggerProvider
            | Kind::ExtraTriggerProvider
            | Kind::MissingWakeProvider
            | Kind::ExtraWakeProvider
            | Kind::MissingComputeProvider
            | Kind::ExtraComputeProvider
            | Kind::UnsupportedMaintenancePosture
            | Kind::UnsupportedArtifactPosture => InvalidInput,
            Kind::SnapshotRead(cause) => match cause.kind() {
                BridgeSnapshotReadErrorKind::ExecutionDenied(cause) => cause.denial_class(),
                BridgeSnapshotReadErrorKind::ExternalSnapshotReadFailure => ExternalEffect,
                BridgeSnapshotReadErrorKind::ObservationRead(_) => Unavailable,
                BridgeSnapshotReadErrorKind::SnapshotIdentityMismatch
                | BridgeSnapshotReadErrorKind::DuplicateRecord
                | BridgeSnapshotReadErrorKind::RecordCountMismatch
                | BridgeSnapshotReadErrorKind::MissingRecord
                | BridgeSnapshotReadErrorKind::ExtraRecord
                | BridgeSnapshotReadErrorKind::ProjectionMaskRejected
                | BridgeSnapshotReadErrorKind::AspectContractValidationDenied => Defect,
            },
            Kind::CorrespondenceAdmission
            | Kind::SnapshotAdmission
            | Kind::SignalExecution(_)
            | Kind::ManagedClockAdmission(_) => Unavailable,
            Kind::SignalContractInstallation
            | Kind::SignalContractMismatch
            | Kind::DependencyOrdinalMismatch
            | Kind::SourcePostureMismatch
            | Kind::ConditionalTransitionMissing => Defect,
            Kind::ExecutionDenied(cause) => cause.denial_class(),
            Kind::Delivery(cause) => cause.denial_class(),
        }
    }

    fn disposition(&self) -> Disposition {
        if let Some(cause) = reportable_cause(&self.kind) {
            return cause.disposition();
        }
        match self.denial_class() {
            DenialClass::InvalidInput => Disposition::CorrectInput,
            DenialClass::Authorization => Disposition::Reauthorize,
            DenialClass::Defect | DenialClass::ExternalEffect => Disposition::Escalate,
            _ => Disposition::Final,
        }
    }

    fn report_code(&self) -> ReportCode {
        ReportCode::new("bridge.conditional").expect("valid static Bridge report code")
    }

    fn diagnostic_summary(&self) -> &'static str {
        SUMMARY
    }
}

fn reportable_cause(kind: &Kind) -> Option<&dyn Reportable> {
    match kind {
        Kind::ExecutionDenied(cause) => Some(cause),
        Kind::Delivery(cause) => Some(cause),
        Kind::SignalExecution(BridgeSignalDenial::Error(cause)) => Some(cause),
        _ => None,
    }
}
