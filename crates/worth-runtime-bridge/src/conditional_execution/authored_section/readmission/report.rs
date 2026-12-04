use super::{BridgeAuthoredReadmissionDenial, BridgeAuthoredSectionDenial};
use crate::conditional_execution::BridgeAuthoredProviderDenial;
use std::{error::Error, fmt};
use worth_execution::report::{DenialClass, Disposition, ReportCode, Reportable};
use worth_signal::facade::durability::SignalOwnerReadmissionDenial;

const SUMMARY: &str = "Bridge refused readmission of the authored section.";

impl fmt::Display for BridgeAuthoredReadmissionDenial {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(SUMMARY)
    }
}

impl Error for BridgeAuthoredReadmissionDenial {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        if let Self::Signal(cause) = self
            && let SignalOwnerReadmissionDenial::Memory(cause) = cause.as_ref()
        {
            return Some(cause);
        }
        match self {
            Self::Memory(cause) => Some(cause),
            _ => self.reportable_cause().map(|cause| cause as &dyn Error),
        }
    }
}

impl Reportable for BridgeAuthoredReadmissionDenial {
    fn denial_class(&self) -> DenialClass {
        use DenialClass::*;
        if let Some(cause) = self.reportable_cause() {
            return cause.denial_class();
        }
        match self {
            Self::Section(cause) => match cause.as_ref() {
                BridgeAuthoredSectionDenial::SizeLimit => Exhausted,
                BridgeAuthoredSectionDenial::ForeignBranch => Authorization,
                BridgeAuthoredSectionDenial::SourceProfileRequired => Unavailable,
                BridgeAuthoredSectionDenial::Malformed
                | BridgeAuthoredSectionDenial::ChecksumMismatch
                | BridgeAuthoredSectionDenial::UnsupportedVersion(_) => InvalidInput,
                BridgeAuthoredSectionDenial::Provider(_) => Unavailable,
                BridgeAuthoredSectionDenial::Backing(_)
                | BridgeAuthoredSectionDenial::SignalCarrier(_)
                | BridgeAuthoredSectionDenial::SignalImage(_)
                | BridgeAuthoredSectionDenial::SemanticContractEncoding
                | BridgeAuthoredSectionDenial::SignalDefinitionMismatch => Defect,
                BridgeAuthoredSectionDenial::Request(cause) => cause.denial_class(),
            },
            Self::Signal(cause) => match cause.as_ref() {
                SignalOwnerReadmissionDenial::Capacity { .. }
                | SignalOwnerReadmissionDenial::MetadataCapacity
                | SignalOwnerReadmissionDenial::IdentityExhausted => Exhausted,
                SignalOwnerReadmissionDenial::ForeignOwner => Authorization,
                SignalOwnerReadmissionDenial::Request(cause) => cause.denial_class(),
                SignalOwnerReadmissionDenial::Memory(_) => Exhausted,
                _ => Unavailable,
            },
            Self::Source(_) | Self::MissingBridgeSection | Self::FreshBindingUnavailable => {
                Unavailable
            }
            Self::Correspondence(
                crate::correspondence::BridgeCorrespondenceDenialKind::CapacityExhausted,
            ) => Exhausted,
            Self::Correspondence(_)
            | Self::SemanticBindingMismatch(_)
            | Self::AliasedBindings { .. }
            | Self::SourceProfileMismatch
            | Self::ConditionalDefinitionMismatch => Conflict,
            Self::UnsupportedProgramFamily => InvalidInput,
            Self::Provider(_) => Unavailable,
            Self::Conditional(cause) => cause.denial_class(),
            Self::SignalNode(cause) => cause.denial_class(),
            Self::Memory(_) => Exhausted,
        }
    }

    fn disposition(&self) -> Disposition {
        if let Some(cause) = self.reportable_cause() {
            return cause.disposition();
        }
        match self.denial_class() {
            DenialClass::InvalidInput => Disposition::CorrectInput,
            DenialClass::Authorization => Disposition::Reauthorize,
            DenialClass::Defect => Disposition::Escalate,
            _ => Disposition::Final,
        }
    }

    fn report_code(&self) -> ReportCode {
        ReportCode::new("bridge.authored_readmission").expect("valid static Bridge report code")
    }

    fn diagnostic_summary(&self) -> &'static str {
        SUMMARY
    }
}

impl BridgeAuthoredReadmissionDenial {
    fn reportable_cause(&self) -> Option<&dyn Reportable> {
        match self {
            Self::Conditional(cause) => Some(cause.as_ref()),
            Self::SignalNode(cause) => Some(cause.as_ref()),
            Self::Provider(BridgeAuthoredProviderDenial::Request(cause)) => Some(cause),
            Self::Section(cause) => match cause.as_ref() {
                BridgeAuthoredSectionDenial::Request(cause)
                | BridgeAuthoredSectionDenial::Provider(BridgeAuthoredProviderDenial::Request(
                    cause,
                )) => Some(cause),
                _ => None,
            },
            Self::Signal(cause) => match cause.as_ref() {
                SignalOwnerReadmissionDenial::Request(cause) => Some(cause),
                _ => None,
            },
            _ => None,
        }
    }
}
