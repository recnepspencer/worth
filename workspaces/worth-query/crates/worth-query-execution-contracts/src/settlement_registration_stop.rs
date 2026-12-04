use crate::full_verification_reason::FullVerificationReason;
use worth_relational::facade::mvcc::{CompanionCellEditStop, CompanionPreflightStop};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettlementRegistrationStop {
    Alignment(FullVerificationReason),
    /// The registration's basis or equality belongs to another source.
    Foreign,
    /// The selected source snapshot cannot be positioned.
    SourceUnavailable,
    Admission(CompanionPreflightStop),
    Edit(CompanionCellEditStop),
}

impl From<CompanionPreflightStop> for SettlementRegistrationStop {
    fn from(value: CompanionPreflightStop) -> Self {
        Self::Admission(value)
    }
}
