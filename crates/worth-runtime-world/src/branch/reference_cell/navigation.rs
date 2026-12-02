//! Undo and redo of a personal workspace: the reference moves to a commit
//! History already retains, at exactly the next generation, authoring no
//! commit. The protection gate refuses the move on any protected or shared
//! reference, under the same lock that installs it.
use super::*;
use worth_proof::ReferenceMoveKind;

impl ProductBranchReferenceCell {
    /// Install `successor` if `expected` is still exactly this cell's head and
    /// the reference's rules admit navigation now. A refusal returns the
    /// successor's custody untouched.
    pub(crate) fn navigate_expected(
        &self,
        expected: &ProductBranchObservation,
        mut successor: ProductBranchHeadProtection,
    ) -> Result<
        ProductBranchReferenceSnapshot,
        (ProductBranchReferenceLoss, ProductBranchHeadProtection),
    > {
        let mut current = self.state.write();
        let refused = |denial, current: &ProductBranchReferenceImage| ProductBranchReferenceLoss {
            denial,
            observed_head: current.snapshot.clone(),
        };
        if let Some(denial) = current.movement.denial() {
            return Err((refused(denial, &current), successor));
        }
        if current.protection.is_none() {
            return Err((
                refused(ProductBranchReferenceCellDenial::Retired, &current),
                successor,
            ));
        }
        if &current.snapshot != expected.snapshot() {
            let mismatch = expected
                .mismatch_against_snapshot(&current.snapshot)
                .expect("snapshot equality and observation comparison must agree");
            return Err((
                refused(
                    ProductBranchReferenceCellDenial::ExpectedHeadMismatch(mismatch),
                    &current,
                ),
                successor,
            ));
        }
        if let Err(denial) = self.policy.admit(
            &current,
            ReferenceMoveKind::Navigate,
            expected.move_decision(),
        ) {
            return Err((refused(denial, &current), successor));
        }
        if let Err(denial) = super::successor_validation::validate_successor_occurrence(
            &current.snapshot,
            successor.snapshot(),
        ) {
            return Err((refused(denial, &current), successor));
        }
        if successor.validate().is_err()
            || successor.snapshot().selected_commit() == current.snapshot.selected_commit()
        {
            return Err((
                refused(
                    ProductBranchReferenceCellDenial::SuccessorProtectionMismatch,
                    &current,
                ),
                successor,
            ));
        }
        let seated = current
            .protection
            .as_ref()
            .is_some_and(ProductBranchHeadProtection::history_is_seated);
        successor.seat_history(seated);
        let after = successor.snapshot().clone();
        let checkouts = current.checkouts;
        let old_image = std::mem::replace(
            &mut *current,
            ProductBranchReferenceImage {
                movement: ProductMovementPhase::Idle,
                snapshot: after.clone(),
                protection: Some(successor),
                checkouts,
            },
        );
        self.policy.advanced(&current);
        drop(current);
        drop(old_image);
        Ok(after)
    }
}
