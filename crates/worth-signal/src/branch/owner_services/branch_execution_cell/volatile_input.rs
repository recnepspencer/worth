//! Exact-basis process-local effects are serialized inside the serving cell.
use std::sync::atomic::Ordering;

use super::advance::map_advance_cell_denial;
use super::{SignalBranchCellAdmissionDenial, SignalBranchExecutionCell};
use crate::branch::owner_services::{SignalBranchCellState, SignalOwnerOperationAdmission};
use crate::branch::{AdmittedSignalBranchBasis, SignalBranchAdvanceDenial as Denial};

impl<D, I, T> SignalBranchExecutionCell<SignalBranchCellState<D, I, T>>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord,
    T: Copy + Ord,
{
    pub(in crate::branch::owner_services) fn with_live_input_state<R>(
        &self,
        admission: &SignalOwnerOperationAdmission<'_>,
        expected: &AdmittedSignalBranchBasis,
        apply: impl FnOnce(&mut SignalBranchCellState<D, I, T>) -> R,
    ) -> Result<R, Denial> {
        let map = |cause| map_advance_cell_denial(cause, self.branch_id);
        self.validate_admission(admission).map_err(map)?;
        let _hold = admission
            .hold_branch_cell()
            .map_err(SignalBranchCellAdmissionDenial::from)
            .map_err(map)?;
        self.counters.record_target_cell_contact();
        self.contacts.fetch_add(1, Ordering::SeqCst);
        let mut cell = self
            .lock_state_after_contention_observation()
            .map_err(map)?;
        self.require_live_posture().map_err(map)?;
        let live = cell
            .observation()
            .map_err(|error| Denial::MutationFailedNoMovement { error })?;
        if let Err(mismatch) = live.compare(expected.observation()) {
            return Err(Denial::BasisMismatch {
                axes: mismatch.axes().to_vec(),
            });
        }
        Ok(apply(&mut cell))
    }
}
