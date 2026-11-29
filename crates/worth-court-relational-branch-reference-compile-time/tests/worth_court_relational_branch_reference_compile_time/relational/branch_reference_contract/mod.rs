use worth_relational::facade::branch::relational_branch_observation;

#[test]
fn empty_relational_targets_remain_runtime_affine_through_branch_identity() {
    let first = relational_branch_observation(
        11,
        "storm",
        worth_foundational::FoundationalBranchTarget::empty(),
        worth_foundational::FoundationalBranchReferenceGeneration::initial(),
    )
    .expect("valid branch");
    let second = relational_branch_observation(
        12,
        "storm",
        worth_foundational::FoundationalBranchTarget::empty(),
        worth_foundational::FoundationalBranchReferenceGeneration::initial(),
    )
    .expect("valid branch");

    assert_ne!(first, second);
    assert!(relational_branch_observation(
        11,
        "   ",
        worth_foundational::FoundationalBranchTarget::empty(),
        worth_foundational::FoundationalBranchReferenceGeneration::initial(),
    )
    .is_err());
}

mod facade_observations;
