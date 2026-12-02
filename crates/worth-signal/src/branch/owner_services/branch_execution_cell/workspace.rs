//! Lock the owner cell for exact workspace retention or selection.
use super::super::{SignalBranchCellState, SignalOwnerOperationAdmission};
use super::SignalBranchExecutionCell;
use crate::branch::SignalWorkspaceSelectionDenial as Denial;

impl<D, I, T> SignalBranchExecutionCell<SignalBranchCellState<D, I, T>>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord,
    T: Copy + Ord,
{
    pub(in crate::branch::owner_services) fn with_workspace_state<R>(
        &self,
        admission: &SignalOwnerOperationAdmission<'_>,
        action: impl FnOnce(&mut SignalBranchCellState<D, I, T>) -> Result<R, Denial>,
    ) -> Result<R, Denial> {
        self.validate_admission(admission)
            .map_err(|_| Denial::OwnerUnavailable)?;
        let _hold = admission
            .hold_branch_cell()
            .map_err(|_| Denial::OwnerUnavailable)?;
        let mut state = self
            .lock_state_after_contention_observation()
            .map_err(|_| Denial::OwnerUnavailable)?;
        self.require_live_posture()
            .map_err(|_| Denial::OwnerUnavailable)?;
        action(&mut state)
    }
}
