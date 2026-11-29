use worth_query_installation::facade::WorthQueryInstalledArtifactContractAuthority;

use super::WorthQueryConvergenceAdmissionDenial;

pub struct WorthQueryConvergenceAdmissionRejection {
    denial: WorthQueryConvergenceAdmissionDenial,
    artifact: Box<WorthQueryInstalledArtifactContractAuthority>,
}

impl WorthQueryConvergenceAdmissionRejection {
    pub(super) fn new(
        denial: WorthQueryConvergenceAdmissionDenial,
        artifact: WorthQueryInstalledArtifactContractAuthority,
    ) -> Self {
        Self {
            denial,
            artifact: Box::new(artifact),
        }
    }

    pub fn denial(&self) -> &WorthQueryConvergenceAdmissionDenial {
        &self.denial
    }

    pub fn into_artifact(self) -> WorthQueryInstalledArtifactContractAuthority {
        *self.artifact
    }
}

impl std::fmt::Debug for WorthQueryConvergenceAdmissionRejection {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorthQueryConvergenceAdmissionRejection")
            .field("denial", &self.denial)
            .field("artifact_admission", &self.artifact.admission_identity())
            .field(
                "artifact_contract",
                &self.artifact.contract().identity().as_str(),
            )
            .finish()
    }
}

crate::query_denial_report!(WorthQueryConvergenceAdmissionRejection, denial => crate::query_denial_description!("query.admission.convergence_admission", from &denial.denial, "Convergence admission denied."));

impl std::error::Error for WorthQueryConvergenceAdmissionRejection {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.denial)
    }
}
