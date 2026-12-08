use worth_store_physical_format::integrity::{
    PhysicalDamageLocalization, PhysicalIntegrityRejection,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootProtocolAdmissionDenial {
    FixedSelectorSlotAbsent(PhysicalDamageLocalization),
    ConflictingFixedSelectorDuplication(PhysicalDamageLocalization),
    AddressedRootAbsent(PhysicalDamageLocalization),
    Validation(PhysicalIntegrityRejection),
    SourceArtifactMismatch,
    SourceRangeMismatch,
    SourceIncarnationMismatch,
    ResidentFrame,
    OwnerProjectionRejected,
}

impl RootProtocolAdmissionDenial {
    pub(in crate::physical_runtime) const fn from_validation(
        rejection: PhysicalIntegrityRejection,
    ) -> Self {
        Self::Validation(rejection)
    }

    pub const fn localization(self) -> Option<PhysicalDamageLocalization> {
        match self {
            Self::FixedSelectorSlotAbsent(localization)
            | Self::ConflictingFixedSelectorDuplication(localization)
            | Self::AddressedRootAbsent(localization) => Some(localization),
            Self::Validation(PhysicalIntegrityRejection::Damaged(localization)) => {
                Some(localization)
            }
            _ => None,
        }
    }
}
