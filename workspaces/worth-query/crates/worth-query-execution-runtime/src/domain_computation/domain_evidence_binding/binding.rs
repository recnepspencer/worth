use crate::domain_computation::provider_session::graph_provider::{
    WorthQueryBoundGraphExecutionAssociation, WorthQueryCompletedDomainEvidenceDerivation,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryConvergenceDomainEvidenceBindingDenial {
    StaleInstallationGeneration,
    DirectOperationRequired,
    WorkflowOperationRequired,
    StageNotInstalled,
    ArtifactContractRequired,
    ReceiptAssociationRequired,
    ExecutionAssociationMismatch,
    EmptyRunIdentity,
    EmptyCandidateSelectionKey,
}

pub struct WorthQueryConvergenceDomainEvidenceBinding {
    derivation: WorthQueryCompletedDomainEvidenceDerivation,
}

impl WorthQueryConvergenceDomainEvidenceBinding {
    pub fn from_completed_execution(
        derivation: WorthQueryCompletedDomainEvidenceDerivation,
    ) -> Self {
        Self { derivation }
    }

    pub fn contract(
        &self,
    ) -> Option<&worth_query_installation::facade::WorthQueryInstalledArtifactContractAuthority>
    {
        Some(self.derivation.contract())
    }

    pub fn candidate_selection_key(&self) -> &str {
        self.derivation.candidate_selection_key()
    }

    pub fn candidate_occurrence_identity(&self) -> &str {
        self.derivation.candidate_occurrence_identity()
    }

    pub fn belongs_to_execution(
        &self,
        association: &WorthQueryBoundGraphExecutionAssociation,
    ) -> bool {
        self.derivation.execution() == association
    }
}

worth_query_admission::query_denial_report!(WorthQueryConvergenceDomainEvidenceBindingDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::StaleInstallationGeneration => description!(
            "query.runtime.convergence_domain_evidence_binding.stale_installation_generation",
            Conflict,
            "Convergence domain evidence binding: stale installation generation.",
        ),
        Self::DirectOperationRequired => description!(
            "query.runtime.convergence_domain_evidence_binding.direct_operation_required",
            InvalidInput,
            "Convergence domain evidence binding: direct operation required.",
        ),
        Self::WorkflowOperationRequired => description!(
            "query.runtime.convergence_domain_evidence_binding.workflow_operation_required",
            InvalidInput,
            "Convergence domain evidence binding: workflow operation required.",
        ),
        Self::StageNotInstalled => description!(
            "query.runtime.convergence_domain_evidence_binding.stage_not_installed",
            Unavailable,
            "Convergence domain evidence binding: stage not installed.",
        ),
        Self::ArtifactContractRequired => description!(
            "query.runtime.convergence_domain_evidence_binding.artifact_contract_required",
            InvalidInput,
            "Convergence domain evidence binding: artifact contract required.",
        ),
        Self::ReceiptAssociationRequired => description!(
            "query.runtime.convergence_domain_evidence_binding.receipt_association_required",
            InvalidInput,
            "Convergence domain evidence binding: receipt association required.",
        ),
        Self::ExecutionAssociationMismatch => description!(
            "query.runtime.convergence_domain_evidence_binding.execution_association_mismatch",
            Conflict,
            "Convergence domain evidence binding: execution association mismatch.",
        ),
        Self::EmptyRunIdentity => description!(
            "query.runtime.convergence_domain_evidence_binding.empty_run_identity",
            InvalidInput,
            "Convergence domain evidence binding: empty run identity.",
        ),
        Self::EmptyCandidateSelectionKey => description!(
            "query.runtime.convergence_domain_evidence_binding.empty_candidate_selection_key",
            InvalidInput,
            "Convergence domain evidence binding: empty candidate selection key.",
        ),
    }
});

impl std::error::Error for WorthQueryConvergenceDomainEvidenceBindingDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
