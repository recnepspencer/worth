//! Select a retained commit at the next generation without authoring a commit.
//! The protection gate judges the admitted kind under the lock that fences the
//! reference for the move.
use super::*;
use worth_proof::ReferenceMoveKind;

/// Exclusive cell barrier held while a step is journaled and its components
/// move. Installing the successor or proving no effect clears it; dropping it
/// unresolved leaves a recovery-required barrier, because a journaled step or
/// a moved component may then disagree with the reference until reopen.
#[must_use = "a step installs its successor, or is proven to have no effect"]
pub(crate) struct WorldProductNavigationPermit {
    cell: ProductBranchReferenceCell,
    expected: ProductBranchReferenceSnapshot,
    armed: bool,
}

impl ProductBranchReferenceCell {
    /// An unresolved navigation still needs the fork that supplied its target.
    pub(crate) fn has_pending_navigation(&self) -> bool {
        matches!(
            self.state.read().movement,
            ProductMovementPhase::NavigationInFlight
                | ProductMovementPhase::NavigationRecoveryRequired
        )
    }

    /// Fence the reference for one step if `expected` is still exactly its
    /// head and its rules admit navigation now.
    pub(crate) fn begin_navigation(
        &self,
        expected: &ProductBranchObservation,
        kind: ReferenceMoveKind,
        requires_merge_authority: bool,
    ) -> Result<WorldProductNavigationPermit, ProductBranchReferenceLoss> {
        let mut current = self.state.write();
        let refused = |denial, current: &ProductBranchReferenceImage| ProductBranchReferenceLoss {
            denial,
            observed_head: current.snapshot.clone(),
        };
        if let Some(denial) = current.movement.denial() {
            return Err(refused(denial, &current));
        }
        if current.protection.is_none() {
            return Err(refused(ProductBranchReferenceCellDenial::Retired, &current));
        }
        if &current.snapshot != expected.snapshot() {
            let mismatch = expected
                .mismatch_against_snapshot(&current.snapshot)
                .expect("snapshot equality and observation comparison must agree");
            return Err(refused(
                ProductBranchReferenceCellDenial::ExpectedHeadMismatch(mismatch),
                &current,
            ));
        }
        if let Err(denial) = self.policy.admit(&current, kind, expected.move_decision()) {
            return Err(refused(denial, &current));
        }
        if requires_merge_authority
            && !expected
                .move_decision()
                .is_some_and(|decision| decision.abilities.merge)
        {
            return Err(refused(
                ProductBranchReferenceCellDenial::Protection(
                    BranchProtectionDenial::MergeAbilityRequired,
                ),
                &current,
            ));
        }
        current.movement = ProductMovementPhase::NavigationInFlight;
        Ok(WorldProductNavigationPermit {
            cell: self.clone(),
            expected: current.snapshot.clone(),
            armed: true,
        })
    }
}

impl WorldProductNavigationPermit {
    /// Install `successor`, the expected head's step at the next generation.
    /// The permit excludes every competing mutation of this reference.
    pub(crate) fn install(
        mut self,
        mut successor: ProductBranchHeadProtection,
        _admitted: &crate::head_move::HeadMoveAdmission,
    ) {
        let mut current = self.cell.state.write();
        let fenced = matches!(current.movement, ProductMovementPhase::NavigationInFlight)
            && current.snapshot == self.expected
            && current.protection.is_some();
        let valid = fenced
            && super::successor_validation::validate_successor_occurrence(
                &current.snapshot,
                successor.snapshot(),
            )
            .is_ok()
            && successor.validate().is_ok()
            && successor.snapshot().selected_commit() != current.snapshot.selected_commit();
        assert!(
            valid,
            "navigation installs the successor of its fenced head"
        );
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
        self.cell.policy.advanced(&current);
        self.armed = false;
        drop(current);
        drop(old_image);
    }

    /// Nothing moved: the reference serves its expected head again.
    pub(crate) fn proven_no_effect(mut self) {
        let mut current = self.cell.state.write();
        if matches!(current.movement, ProductMovementPhase::NavigationInFlight) {
            current.movement = ProductMovementPhase::Idle;
        }
        self.armed = false;
    }
}

impl Drop for WorldProductNavigationPermit {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let mut current = self.cell.state.write();
        if matches!(current.movement, ProductMovementPhase::NavigationInFlight) {
            current.movement = ProductMovementPhase::NavigationRecoveryRequired;
        }
    }
}
