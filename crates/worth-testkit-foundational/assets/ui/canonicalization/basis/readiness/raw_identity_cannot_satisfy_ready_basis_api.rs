use worth_foundational::CanonicalBasisReadyArtifact;
use worth_foundational_identities::facade::BoundaryHandle;

fn requires_ready_basis(_: CanonicalBasisReadyArtifact) {}

fn main() {
    requires_ready_basis(BoundaryHandle::new(7));
}
