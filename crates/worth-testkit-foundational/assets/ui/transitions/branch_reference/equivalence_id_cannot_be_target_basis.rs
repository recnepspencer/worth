use worth_foundational::{
    FoundationalBranchId, FoundationalBranchReferenceGeneration,
    FoundationalBranchReferenceObservation, FoundationalBranchTarget,
};
use worth_foundational_identities::facade::EquivalenceBasisId;

fn main() {
    let _observation = FoundationalBranchReferenceObservation::new(
        FoundationalBranchId::new("main").expect("valid branch"),
        FoundationalBranchTarget::basis(EquivalenceBasisId::new(7)),
        FoundationalBranchReferenceGeneration::initial(),
    );
}
