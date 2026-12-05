use worth_foundational::{
    boundary_evidence, BoundaryArtifactField, BoundaryArtifactLocator,
    FoundationalBoundaryEvidenceFreshnessPosture, FoundationalBoundaryEvidenceReceiptBoundary,
    FoundationalBoundaryEvidenceSourceBasis, FoundationalBoundaryEvidenceSupportBasisDisclosure,
    FoundationalCommitId, FoundationalCommitParentBasis, FoundationalCommitParentageLocator,
    FoundationalTransitionLocator,
};
use worth_foundational_identities::facade::{BoundaryArtifactId, BoundaryHandle};

fn main() {
    let _ = boundary_evidence()
        .support()
        .published_evidence()
        .with_basis_disclosure(FoundationalBoundaryEvidenceSupportBasisDisclosure::StaleBasis)
        .attested_by(
            boundary_evidence()
                .receipt()
                .blocked_closeout(FoundationalBoundaryEvidenceReceiptBoundary::transition(
                    FoundationalTransitionLocator::CommitParentage(
                        FoundationalCommitParentageLocator::new(
                            FoundationalCommitId::new(BoundaryHandle::new(50)),
                            FoundationalCommitParentBasis::new(
                                worth_foundational_identities::facade::EquivalenceBasisId::new(51),
                            ),
                        ),
                    ),
                ))
                .with_provenance(
                    boundary_evidence()
                        .provenance()
                        .historical(FoundationalBoundaryEvidenceSourceBasis::boundary_artifact(
                            BoundaryArtifactLocator::new(
                                BoundaryArtifactId::new(5),
                                BoundaryArtifactField::Basis,
                            ),
                        ))
                        .with_freshness(FoundationalBoundaryEvidenceFreshnessPosture::StaleRetained)
                        .unwrap_success(),
                ),
        );
}

trait UnwrapSuccess<T> {
    fn unwrap_success(self) -> T;
}

impl<T, E> UnwrapSuccess<T> for worth_proof::TransitionOutcome<T, E> {
    fn unwrap_success(self) -> T {
        match self {
            worth_proof::TransitionOutcome::Success(value) => value,
            _ => panic!("expected success"),
        }
    }
}
