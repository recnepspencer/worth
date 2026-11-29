//! Directory correction restrictions are checked against installed meaning.
mod correction_shape;
use super::WorthQueryProductRuntime;

/// Installed-use distinction; neither variant carries execution authority.
pub enum DirectoryCorrectionShapeUse<'a> {
    OriginalExecution(
        &'a worth_query_installation::facade::WorthQueryCompiledApplicationOperationContracts,
    ),
    CorrectionPreparation,
}

/// Requirements to finish at the actual operation admission owner.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DirectoryCorrectionShapeAdmission {
    ExistingShape,
    /// `inbound` records whether the installed external effect declares a
    /// canonical inbound completion; an original may settle by dispatch alone.
    ExternalOriginalRecoveryOnly {
        inbound: bool,
    },
    NativeRecordedCorrection,
}

impl DirectoryCorrectionShapeAdmission {
    /// `Some(inbound)` when the operation admission owner must still require
    /// external original custody from the supplier.
    pub fn external_original_inbound(self) -> Option<bool> {
        match self {
            Self::ExistingShape | Self::NativeRecordedCorrection => None,
            Self::ExternalOriginalRecoveryOnly { inbound } => Some(inbound),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryDurableStateAdmissionDenial {
    UnsupportedCorrectionRelationPreimage,
    UnsupportedCorrectionCoupledOutputs,
    UnsupportedCorrectionCompensation,
    UnsupportedCorrectionOutputMaterial,
    UndeclaredSupplierCapabilities,
}

impl WorthQueryProductRuntime {
    pub(crate) fn is_directory_home(&self) -> bool {
        self.fields().owner.owner_identity().durable().is_some()
    }
}

worth_query_admission::query_denial_report!(WorthQueryDurableStateAdmissionDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::UnsupportedCorrectionRelationPreimage => description!(
            "query.runtime.durable_state_admission.unsupported_correction_relation_preimage",
            InvalidInput,
            "Durable state admission: unsupported correction relation preimage.",
        ),
        Self::UnsupportedCorrectionCoupledOutputs => description!(
            "query.runtime.durable_state_admission.unsupported_correction_coupled_outputs",
            InvalidInput,
            "Durable state admission: unsupported correction coupled outputs.",
        ),
        Self::UnsupportedCorrectionCompensation => description!(
            "query.runtime.durable_state_admission.unsupported_correction_compensation",
            InvalidInput,
            "Durable state admission: unsupported correction compensation.",
        ),
        Self::UnsupportedCorrectionOutputMaterial => description!(
            "query.runtime.durable_state_admission.unsupported_correction_output_material",
            InvalidInput,
            "Durable state admission: unsupported correction output material.",
        ),
        Self::UndeclaredSupplierCapabilities => description!(
            "query.runtime.durable_state_admission.undeclared_supplier_capabilities",
            InvalidInput,
            "Durable state admission: undeclared supplier capabilities.",
        ),
    }
});

impl std::error::Error for WorthQueryDurableStateAdmissionDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
