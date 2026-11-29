//! Durable correction shapes are admitted from installed original meaning.
use super::{
    DirectoryCorrectionShapeAdmission as Admission, DirectoryCorrectionShapeUse as Use,
    WorthQueryDurableStateAdmissionDenial as Denial, WorthQueryProductRuntime,
};
mod compensation;
use worth_query_installation::facade::{
    InstalledCorrectionBinding, WorthQueryInstalledAftermathContract,
};
impl WorthQueryProductRuntime {
    /// Qualify installed native source meaning without granting current request authority.
    pub fn admit_native_correction_source_owner(
        &self,
        contracts: &worth_query_installation::facade::WorthQueryCompiledApplicationOperationContracts,
        correction: Option<&InstalledCorrectionBinding>,
    ) -> Result<(), Denial> {
        if !self.is_directory_home() {
            return Ok(());
        }
        self.admit_directory_original_shape(contracts, correction)
            .map(|_| ())
    }

    /// Preflight of the installed inverse for a genuine correction handoff.
    /// The publication owner separately requires private Prepared/Replay provenance.
    pub fn admit_native_correction_inverse(
        &self,
        contracts: &worth_query_installation::facade::WorthQueryCompiledApplicationOperationContracts,
    ) -> Result<(), Denial> {
        if !self.is_directory_home() {
            return Ok(());
        }
        use worth_query_installation::facade::{
            InstalledExternalEffectContract, PublishedAftermathPosture,
        };
        if !matches!(
            contracts.external_effect(),
            InstalledExternalEffectContract::None
        ) || contracts.aftermath().is_some_and(|aftermath| {
            aftermath.published_posture() != PublishedAftermathPosture::Irreversible
                || aftermath.mechanism().is_some()
        }) {
            return Err(Denial::UnsupportedCorrectionCompensation);
        }
        Ok(())
    }

    pub(crate) fn admit_directory_original_shape(
        &self,
        contracts: &worth_query_installation::facade::WorthQueryCompiledApplicationOperationContracts,
        correction: Option<&InstalledCorrectionBinding>,
    ) -> Result<Admission, Denial> {
        self.classify_directory_correction_shape(
            contracts.aftermath(),
            correction,
            Use::OriginalExecution(contracts),
        )
    }

    pub(crate) fn admit_directory_correction_shape(
        &self,
        aftermath: Option<&WorthQueryInstalledAftermathContract>,
        correction: Option<&InstalledCorrectionBinding>,
    ) -> Result<(), Denial> {
        self.classify_directory_correction_shape(aftermath, correction, Use::CorrectionPreparation)
            .map(|_requirements| ())
    }

    fn classify_directory_correction_shape(
        &self,
        aftermath: Option<&WorthQueryInstalledAftermathContract>,
        correction: Option<&InstalledCorrectionBinding>,
        usage: Use<'_>,
    ) -> Result<Admission, Denial> {
        if !self.is_directory_home() {
            return Ok(Admission::ExistingShape);
        }
        if let Some(aftermath) = aftermath.filter(|contract| contract.mechanism().is_some()) {
            return match correction {
                Some(binding) => compensation::classify_native(aftermath, binding, usage),
                None => compensation::classify(aftermath, usage),
            };
        }
        if correction.is_some_and(|binding| !binding.declaration().coupled_outputs().is_empty()) {
            return Err(Denial::UnsupportedCorrectionCoupledOutputs);
        }
        if correction.is_some_and(|binding| {
                binding.declaration().authored_identity().is_some()
                    || !binding.declaration().source_output_fields().is_empty()
            })
        {
            return Err(Denial::UnsupportedCorrectionOutputMaterial);
        }
        Ok(Admission::ExistingShape)
    }
}
