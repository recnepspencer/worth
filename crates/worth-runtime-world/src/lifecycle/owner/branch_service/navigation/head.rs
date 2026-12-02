//! The head one step installs, live and on readmission.
use super::*;
use crate::durability::WorldReadmissionDenial;
use crate::history::CompositeRuntimeWorldCommit;
use std::sync::Arc;

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    /// The protection the moved head carries: the target occurrence rebased
    /// onto the moved Relational head and the unchanged Signal and Bridge
    /// bases, at the next generation.
    pub(super) fn navigated_head(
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

    /// Readmission installs a journaled step: `target`'s commit at the next
    /// generation of `before`'s reference, bound to the Relational head the
    /// step left. The recorded rules are installed after every head, so the
    /// step is not judged again.
    pub(crate) fn install_readmitted_navigation(
        &self,
        before: &ProductBranchObservation,
        target: &ProductBranchObservation,
        relational: AdmittedRelationalBranchBasis,
    ) -> Result<ProductBranchObservation, WorldReadmissionDenial> {
        let successor = self
            .navigated_head(before, target.snapshot().shared_commit(), relational)
            .map_err(|denial| match denial {
                Denial::Correspondence => WorldReadmissionDenial::BranchLineage,
                _ => WorldReadmissionDenial::RecoveryCapacity,
            })?;
        let cell = self
            .state
            .branches
            .branch_cell_by_lifecycle(before.lifecycle_incarnation())
            .ok_or(WorldReadmissionDenial::BranchLineage)?;
        cell.restore_readmitted_horizon(before.snapshot(), successor)
            .map_err(|_| WorldReadmissionDenial::BranchLineage)?;
        cell.observe(&self.state.history, &self.state.retention)
            .map_err(|_| WorldReadmissionDenial::RecoveryCapacity)
    }

    /// The reference refused after Relational moved: return Relational to the
    /// expected head's commit, so both owners still agree on the head.
    pub(super) fn restore_relational(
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

    /// The target is another commit on the head's own first-parent line,
    /// observed on the head's reference at the head's revision: an ancestor
    /// the head descends from by first parents, or a commit descending from
    /// the head by first parents. A merged parent leads to neither.
    pub(super) fn require_first_parent_line(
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
