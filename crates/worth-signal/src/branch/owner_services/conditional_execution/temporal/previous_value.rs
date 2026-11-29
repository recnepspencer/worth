//! Previous value access on the same admitted clock and conditional evaluation.
use std::sync::{Arc, TryLockError};

use crate::data::temporal::{TemporalPreviousValueReference, TemporalWakeId, WakeOrdinal};

use super::super::SignalConditionalEvaluationAdmission;
use super::{SignalConditionalTemporalPartition, SignalConditionalTemporalPartitionDenial};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignalConditionalTemporalPreviousValueDenial {
    Execution(worth_execution::WorkCeilingDenial),
    ForeignEvaluation,
    SlotBusy,
    SlotPoisoned,
    NodeUnavailable,
    Partition(SignalConditionalTemporalPartitionDenial),
}

impl<D, I, T> SignalConditionalTemporalPartition<D, I, T>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord,
    T: Copy + Ord,
{
    /// Captures the output identity and aspect version in the last settled
    /// slot. Before the first evaluation, the exact admitted graph seed is
    /// the prior state. The named wake must still be ready on this clock.
    pub fn previous_temporal_value(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        evaluation: &SignalConditionalEvaluationAdmission,
        wake: TemporalWakeId,
        ready_ordinal: WakeOrdinal,
    ) -> Result<TemporalPreviousValueReference, SignalConditionalTemporalPreviousValueDenial> {
        use SignalConditionalTemporalPreviousValueDenial as Denial;

        execution
            .run_native_with_checkpoint(|work| work.checkpoint(1))
            .map_err(Denial::Execution)?
            .0
            .map_err(|stop| Denial::Execution(worth_execution::WorkCeilingDenial::Stopped(stop)))?;
        if !Arc::ptr_eq(&self.temporal_lineage, &evaluation.temporal_lineage) {
            return Err(Denial::ForeignEvaluation);
        }
        let state = evaluation
            .execution
            .try_lock()
            .map_err(|cause| match cause {
                TryLockError::WouldBlock => Denial::SlotBusy,
                TryLockError::Poisoned(_) => Denial::SlotPoisoned,
            })?;
        let node = evaluation.contract.node();
        let (version, identity) = match &state.slot {
            Some(slot) => slot.partition.settled_value_components(node),
            None => evaluation
                .retained_basis
                .storage
                .settled_value_components(node),
        }
        .ok_or(Denial::NodeUnavailable)?;
        self.with_admitted_partition(|state| {
            use SignalConditionalTemporalPartitionDenial::TemporalOperation;
            let access = state
                .temporal
                .grant_previous_value_access(self.basis.owner_branch_id(), wake)
                .map_err(TemporalOperation)?;
            if access.ready_ordinal() != ready_ordinal {
                return Err(TemporalOperation(
                    crate::data::error::SignalError::invalid_input(
                        "temporal previous-value access belongs to a different ready occurrence",
                    ),
                ));
            }
            state
                .temporal
                .capture_previous_value_reference(&access, node, version, identity, None)
                .map_err(TemporalOperation)
        })
        .map_err(Denial::Partition)
    }
}
