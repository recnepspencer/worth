//! One undo or redo step of a personal workspace reference.
//!
//! The reference moves along its own first-parent line: back to a first-parent
//! ancestor of its head (undo) or forward to a retained commit that descends
//! from its head by first parents (redo). Which commit one step reaches is the
//! caller's: a modal group spans every commit it adopted. Relational moves its
//! branch head to that commit's retained root; World then installs the same
//! commit occurrence, rebased onto the moved component heads, at the next
//! generation. No commit is authored.
use super::*;
use crate::history::CompositeRuntimeWorldCommit;
use crate::lifecycle::ports::RuntimeWorldObservationService as _;
use crate::lifecycle::ProductBranchNavigationDenial as Denial;
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_proof::ReferenceMoveKind;
use worth_relational::facade::branch::AdmittedRelationalBranchBasis;

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    pub(super) fn navigate_product_branch(
        &self,
        request: &ExecutionRequest<'_, '_>,
        expected: &ProductBranchObservation,
        target: &ProductBranchObservation,
    ) -> Result<ProductBranchObservation, Denial> {
        if self.state.durable.is_some() {
            return Err(Denial::DurableHomeUnsupported);
        }
        self.require_first_parent_line(request, expected, target)?;
        if expected.basis().signal_basis().observation()
            != target.basis().signal_basis().observation()
        {
            return Err(Denial::SignalComponentChanged);
        }
        let _operation = self
            .reserve_creation_operation()
            .map_err(|()| Denial::OwnerUnavailable)?;
        let scope = self
            .admit_product_branch_currentness(expected)
            .map_err(Denial::Branch)?;
        let cell = self
            .state
            .branches
            .branch_cell_by_lifecycle(expected.lifecycle_incarnation())
            .ok_or(Denial::HeadMoved)?;
        // Judged now so a protected reference refuses before any component
        // moves; judged again under the cell's lock when it installs.
        cell.admit_guarded_move(
            expected,
            ReferenceMoveKind::Navigate,
            expected.move_decision(),
        )
        .map_err(Denial::Protection)?;
        // The head cannot move while Relational moves its branch to the target.
        let relational = scope
            .while_current((), |(), _| {
                self.navigate_relational(request, expected, target)
            })
            .map_err(|_| Denial::HeadMoved)??;
        let successor =
            match self.navigated_head(expected, target.snapshot().shared_commit(), relational) {
                Ok(successor) => successor,
                Err(denial) => return Err(self.restore_relational(request, expected, denial)),
            };
        match cell.navigate_expected(expected, successor) {
            Ok(_) => {}
            Err((loss, _successor)) => {
                let denial = match loss.protection_denial() {
                    Some(protection) => Denial::Protection(protection),
                    None => Denial::HeadMoved,
                };
                return Err(self.restore_relational(request, expected, denial));
            }
        }
        cell.observe(&self.state.history, &self.state.retention)
            .map_err(|denial| Denial::Branch(super::map_observation_denial(denial)))
    }

    /// Move the Relational branch head to the target's retained commit.
    fn navigate_relational(
        &self,
        request: &ExecutionRequest<'_, '_>,
        expected: &ProductBranchObservation,
        target: &ProductBranchObservation,
    ) -> Result<AdmittedRelationalBranchBasis, Denial> {
        let current = expected.basis().relational_basis();
        let retained = target.basis().relational_basis();
        if current.descriptor().reference().target() == retained.descriptor().reference().target() {
            return Ok(current.clone());
        }
        self.state
            .relational_services()
            .lifecycle_port()
            .navigate_branch(request, current, retained)
            .map_err(|stop| match stop {
                worth_relational::facade::branch::RelationalBranchTransitionStop::Denied(
                    denial,
                ) => Denial::Relational(denial),
                _ => Denial::RecoveryRequired,
            })
    }

    /// The protection the moved head carries: the target occurrence rebased
    /// onto the moved Relational head and the unchanged Signal and Bridge
    /// bases, at the next generation.
    fn navigated_head(
        &self,
        expected: &ProductBranchObservation,
        target: Arc<CompositeRuntimeWorldCommit>,
        relational: AdmittedRelationalBranchBasis,
    ) -> Result<ProductBranchHeadProtection, Denial> {
        let current = expected.basis();
        let basis = self.issue_successor_basis(
            relational,
            current.signal_basis().clone(),
            current.correspondence_basis().clone(),
        );
        if !self.successor_correspondence_is_valid(&basis) {
            return Err(Denial::Correspondence);
        }
        let head = self
            .state
            .retention
            .issue_product_head(&basis)
            .map_err(|_| Denial::Retention)?;
        let commit = Arc::new(
            CompositeRuntimeWorldCommit::navigated(&target, basis)
                .map_err(|_| Denial::Retention)?,
        );
        let history = self
            .state
            .history
            .protect_product_head(&commit)
            .map_err(|_| Denial::Retention)?;
        let generation = expected
            .reference_generation()
            .advance()
            .map_err(|_| Denial::Retention)?;
        let snapshot = ProductBranchReferenceSnapshot::owner_issued(
            self.owner_identity(),
            expected.branch_identity().clone(),
            expected.lifecycle_incarnation(),
            generation,
            commit,
        )
        .map_err(|_| Denial::Retention)?;
        ProductBranchHeadProtection::bootstrap_issued(snapshot, head, history)
            .map_err(|_| Denial::Retention)
    }

    /// The reference refused after Relational moved: return Relational to the
    /// expected head's commit, so both owners still agree on the head.
    fn restore_relational(
        &self,
        request: &ExecutionRequest<'_, '_>,
        expected: &ProductBranchObservation,
        cause: Denial,
    ) -> Denial {
        let original = expected.basis().relational_basis();
        let Some(moved) = self
            .state
            .relational_services()
            .basis_port()
            .admit_branch_basis(original.identity())
            .ok()
        else {
            return Denial::RecoveryRequired;
        };
        if moved.descriptor().reference().target() == original.descriptor().reference().target() {
            return cause;
        }
        match self
            .state
            .relational_services()
            .lifecycle_port()
            .navigate_branch(request, &moved, original)
        {
            Ok(_) => cause,
            Err(_) => Denial::RecoveryRequired,
        }
    }
}

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    /// The target is another commit on the head's own first-parent line,
    /// observed on the head's reference at the head's revision: an ancestor
    /// the head descends from by first parents, or a commit descending from
    /// the head by first parents. A merged parent leads to neither.
    fn require_first_parent_line(
        &self,
        request: &ExecutionRequest<'_, '_>,
        expected: &ProductBranchObservation,
        target: &ProductBranchObservation,
    ) -> Result<(), Denial> {
        use crate::history::FastForwardRelation::FastForward;
        let same_reference = target.branch_identity() == expected.branch_identity()
            && target.lifecycle_incarnation() == expected.lifecycle_incarnation()
            && target.reference_generation() == expected.reference_generation();
        let (head, step) = (expected.selected_commit(), target.selected_commit());
        if !same_reference || step == head {
            return Err(Denial::NotOnFirstParentLine);
        }
        let history = &self.state.history;
        let descends = |from, to| {
            history
                .first_parent_fast_forward(request, from, to, None)
                .map(|relation| relation.relation() == FastForward)
                .map_err(|_| Denial::NotOnFirstParentLine)
        };
        if descends(step, head)? || descends(head, step)? {
            Ok(())
        } else {
            Err(Denial::NotOnFirstParentLine)
        }
    }
}
