use super::{
    ProductBranchHeadProtection, ProductBranchReferenceCellDenial, ProductBranchReferenceSnapshot,
};

pub(super) fn validate_successor(
    current: &ProductBranchReferenceSnapshot,
    successor: &ProductBranchHeadProtection,
) -> Result<(), ProductBranchReferenceCellDenial> {
    let successor_snapshot = successor.snapshot();
    validate_successor_snapshot(current, successor_snapshot)?;
    if successor.product_head().owner_identity() != successor_snapshot.owner()
        || !successor
            .product_head()
            .matches_basis(successor_snapshot.commit().basis())
        || successor.product_head_history().owner_identity() != successor_snapshot.owner()
        || !successor
            .product_head_history()
            .matches_commit(successor_snapshot.commit())
        || successor.transfer_receipt().is_none()
    {
        return Err(ProductBranchReferenceCellDenial::SuccessorProtectionMismatch);
    }
    Ok(())
}

pub(super) fn validate_successor_snapshot(
    current: &ProductBranchReferenceSnapshot,
    successor_snapshot: &ProductBranchReferenceSnapshot,
) -> Result<(), ProductBranchReferenceCellDenial> {
    validate_successor_occurrence(current, successor_snapshot)?;
    if successor_snapshot.commit().parent().mainline() != Some(current.selected_commit()) {
        return Err(ProductBranchReferenceCellDenial::FastForwardRequired);
    }
    Ok(())
}

/// What every move of a reference keeps, whatever commit it selects: the same
/// owner, branch and incarnation, at exactly the next generation. A
/// publication also requires the current head as first parent; a navigation
/// selects a retained commit instead.
pub(super) fn validate_successor_occurrence(
    current: &ProductBranchReferenceSnapshot,
    successor_snapshot: &ProductBranchReferenceSnapshot,
) -> Result<(), ProductBranchReferenceCellDenial> {
    if successor_snapshot.owner() != current.owner() {
        return Err(ProductBranchReferenceCellDenial::SuccessorOwnerMismatch);
    }
    if successor_snapshot.branch() != current.branch() {
        return Err(ProductBranchReferenceCellDenial::SuccessorBranchMismatch);
    }
    if successor_snapshot.lifecycle() != current.lifecycle() {
        return Err(ProductBranchReferenceCellDenial::SuccessorLifecycleMismatch);
    }
    let expected_generation = current
        .generation()
        .advance()
        .map_err(|_| ProductBranchReferenceCellDenial::GenerationExhausted)?;
    if successor_snapshot.generation() != expected_generation {
        return Err(
            ProductBranchReferenceCellDenial::SuccessorGenerationMismatch {
                expected: expected_generation,
                actual: successor_snapshot.generation(),
            },
        );
    }
    Ok(())
}
