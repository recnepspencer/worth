use std::{fmt, io};
use worth_execution::report::{DenialClass, Disposition, ReportCode, Reportable, RetryHint};

#[derive(Debug)]
pub enum ScrubStepDenial {
    InvalidBudget,
    BudgetTooSmall { required_bytes: u64 },
    ForeignCursor,
    RootProtection(crate::physical_runtime::PhysicalReadProtectionDenial),
    Admission(crate::physical_runtime::PhysicalIntegrityScrubRequestDenial),
    Media(worth_store_physical_backend::ArtifactTreeFailure),
    Directory(io::Error),
    ReadDeferred(crate::physical_runtime::PhysicalIntegrityScrubReadDeferral),
    Allocation,
    InvalidCatalog,
    InvalidArtifactLength { bytes: u64 },
    InvalidWalArtifact,
    SourceChanged,
}

impl Reportable for ScrubStepDenial {
    fn denial_class(&self) -> DenialClass {
        match self {
            Self::InvalidBudget | Self::BudgetTooSmall { .. } | Self::ForeignCursor => {
                DenialClass::InvalidInput
            }
            Self::Allocation | Self::Admission(_) => DenialClass::Exhausted,
            Self::SourceChanged => DenialClass::Indeterminate,
            Self::InvalidCatalog
            | Self::InvalidArtifactLength { .. }
            | Self::InvalidWalArtifact => DenialClass::Invariant,
            Self::RootProtection(_)
            | Self::ReadDeferred(_)
            | Self::Media(_)
            | Self::Directory(_) => DenialClass::Unavailable,
        }
    }

    fn disposition(&self) -> Disposition {
        match self {
            Self::InvalidBudget | Self::BudgetTooSmall { .. } | Self::ForeignCursor => {
                Disposition::CorrectInput
            }
            Self::SourceChanged => Disposition::Retry(RetryHint::AfterBasisAdvance),
            Self::Allocation | Self::Admission(_) | Self::ReadDeferred(_) => {
                Disposition::Retry(RetryHint::AfterBackoff)
            }
            _ => Disposition::Escalate,
        }
    }

    fn report_code(&self) -> ReportCode {
        ReportCode::new("store.physical.scrub.step").expect("static report code")
    }

    fn diagnostic_summary(&self) -> &'static str {
        match self {
            Self::InvalidBudget => "Scrub requires a positive duration and byte budget.",
            Self::BudgetTooSmall { .. } => "The byte budget cannot fund the next physical window.",
            Self::ForeignCursor => "The scrub cursor belongs to another Store observer.",
            Self::SourceChanged => "The media changed during the scrub pass.",
            Self::InvalidCatalog
            | Self::InvalidArtifactLength { .. }
            | Self::InvalidWalArtifact => "Scrub could not establish a canonical artifact scope.",
            _ => "The scrub pass could not acquire its next window.",
        }
    }
}

impl fmt::Display for ScrubStepDenial {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "storage scrub stopped ({self:?})")
    }
}

impl std::error::Error for ScrubStepDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Directory(error) => Some(error),
            _ => None,
        }
    }
}
