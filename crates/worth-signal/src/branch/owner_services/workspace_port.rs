//! World can retain a current point and select a retained point on the same cell.
use super::basis_port::SignalBranchBasisPort;
use crate::branch::owner_services::SignalBranchCellState;
use crate::branch::AdmittedSignalBranchBasis;
use worth_execution::ExecutionRequest;

/// Mutation service of an owning Signal composition.
pub struct SignalWorkspacePort<D, I, T>(pub(crate) SignalBranchBasisPort<D, I, T>)
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord,
    T: Copy + Ord;

#[derive(Debug)]
pub enum SignalWorkspaceSelectionDenial {
    OwnerUnavailable,
    ForeignBasis,
    HeadMoved,
    RetainedPointUnavailable,
    Capacity,
}

use SignalWorkspaceSelectionDenial as Denial;

impl<D, I, T> SignalWorkspacePort<D, I, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    /// Keep the current point writable after a later navigation selects it.
    pub fn retain_workspace_point(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        basis: &AdmittedSignalBranchBasis,
    ) -> Result<(), Denial> {
        self.with_workspace_cell(basis, |state| {
            state.retain_workspace_point(execution, basis)
        })
    }

    /// Whether `expected`'s cell currently serves a retained point selected
    /// across an ancestor fork boundary.
    pub fn has_cross_branch_selection(&self, expected: &AdmittedSignalBranchBasis) -> bool {
        self.with_workspace_cell(expected, |state| Ok(state.has_cross_branch_selection()))
            .unwrap_or(false)
    }

    /// Prepare the retained point under the exact current cell. Install it
    /// only when the caller has successfully prepared and moved its siblings.
    pub fn select_workspace_point<P, E>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        expected: &AdmittedSignalBranchBasis,
        target: &AdmittedSignalBranchBasis,
        prepare: impl FnOnce() -> Result<P, E>,
    ) -> Result<Result<P, E>, Denial> {
        let owner = self
            .0
            .upgrade_owner()
            .map_err(|_| Denial::OwnerUnavailable)?;
        if !owner.basis_has_owner_affinity(target) {
            return Err(Denial::ForeignBasis);
        }
        if expected.branch_id() != target.branch_id() {
            let admission = owner.admit().map_err(|_| Denial::OwnerUnavailable)?;
            let is_ancestor = owner
                .metadata
                .is_branch_ancestor(&admission, target.branch_id(), expected.branch_id())
                .map_err(|_| Denial::OwnerUnavailable)?;
            drop(admission);
            if !is_ancestor {
                return Err(Denial::ForeignBasis);
            }
            if target.0.workspace_point.get().is_none() {
                let _ = self.retain_workspace_point(execution, target);
            }
            return self.with_workspace_cell(expected, |state| {
                state.retain_workspace_point(execution, expected)?;
                let install = state.prepare_cross_branch_workspace_selection(target)?;
                let prepared = prepare();
                if prepared.is_ok() {
                    install(state);
                }
                Ok(prepared)
            });
        }
        self.with_workspace_cell(expected, |state| {
            state.retain_workspace_point(execution, expected)?;
            let install = SignalBranchCellState::prepare_workspace_selection(target)?;
            let prepared = prepare();
            if prepared.is_ok() {
                install(state);
            }
            Ok(prepared)
        })
    }

    pub(super) fn with_workspace_cell<R>(
        &self,
        expected: &AdmittedSignalBranchBasis,
        action: impl FnOnce(&mut SignalBranchCellState<D, I, T>) -> Result<R, Denial>,
    ) -> Result<R, Denial> {
        let owner = self
            .0
            .upgrade_owner()
            .map_err(|_| Denial::OwnerUnavailable)?;
        if !owner.basis_has_owner_affinity(expected) {
            return Err(Denial::ForeignBasis);
        }
        let admission = owner.admit().map_err(|_| Denial::OwnerUnavailable)?;
        let id = expected.owner_branch_id();
        let cell = owner
            .lookup_cell(&admission, id)
            .map_err(|_| Denial::OwnerUnavailable)?;
        cell.with_workspace_state(&admission, |state| {
            let live = state.observation().map_err(|_| Denial::HeadMoved)?;
            if !owner.is_current_canonical_basis(expected, id, cell.incarnation().get(), &live) {
                return Err(Denial::HeadMoved);
            }
            action(state)
        })
    }
}
