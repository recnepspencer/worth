//! Live input effects use the durable owner's exact cell and publication exclusion.
use super::*;
use crate::branch::AdmittedSignalBranchBasis;
use crate::data::error::SignalError;
use crate::data::handle::NodeId;
use crate::data::temporal::{ClockAdvanceRequest, ReadyTemporalWake, ScheduledTemporalWake};
use worth_execution::ExecutionRequest;
use SignalDurableAdvanceDenial as Denial;

impl<D, I, E, Ctx, T> SignalDurableBranchMutationPort<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    /// Publish a sample without assigning a durable advance or changing its basis.
    pub fn update_volatile_input(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        expected: &AdmittedSignalBranchBasis,
        node: NodeId,
        value: u64,
    ) -> Result<ScheduledTemporalWake, Denial> {
        self.with_live_input_state(execution, expected, |cell| {
            cell.update_volatile_input(execution, node, value)
        })
    }

    /// Advance the serving clock and consume the source's ready wake.
    pub fn take_volatile_input_wake(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        expected: &AdmittedSignalBranchBasis,
        node: NodeId,
        advance: ClockAdvanceRequest,
    ) -> Result<Option<ReadyTemporalWake>, Denial> {
        self.with_live_input_state(execution, expected, |cell| {
            cell.take_volatile_input_wake(node, advance)
        })
    }

    /// Deliver a keyed sample through the same exact-cell admission as scalar input.
    pub fn publish_observed<Value>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        expected: &AdmittedSignalBranchBasis,
        channel: &super::super::InstalledSignalObservedChannel,
        key: worth_foundational::facade::EntityId,
        value: Value,
        sample_clock: &dyn Fn() -> Option<ClockAdvanceRequest>,
    ) -> Result<
        Result<super::super::SignalObservedPublication, super::super::SignalObservedIngestRefusal>,
        Denial,
    >
    where
        Value: Copy + Eq + Send + Sync + 'static,
    {
        self.with_live_input_state(execution, expected, |cell| {
            cell.publish_observed(execution, channel, key, value, sample_clock)
        })
    }

    /// Settle the existing Signal freshness wake for an admitted key.
    pub fn take_observed_wake(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        expected: &AdmittedSignalBranchBasis,
        channel: &super::super::InstalledSignalObservedChannel,
        key: worth_foundational::facade::EntityId,
        sample_clock: &dyn Fn() -> Option<ClockAdvanceRequest>,
    ) -> Result<Option<ReadyTemporalWake>, Denial> {
        self.with_live_input_state(execution, expected, |cell| {
            cell.take_observed_wake(channel, key, sample_clock)
        })
    }

    fn with_live_input_state<R>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        expected: &AdmittedSignalBranchBasis,
        apply: impl FnOnce(&mut super::super::SignalBranchCellState<D, I, T>) -> Result<R, SignalError>,
    ) -> Result<R, Denial> {
        use super::super::mutation_port::{
            map_advance_admission_denial, map_advance_registry_denial,
        };
        execution.consult().map_err(Denial::Request)?;
        let state = self.state.upgrade().ok_or(Denial::OwnerUnavailable)?;
        let owner = state.owner()?;
        if !owner.basis_has_owner_affinity(expected) {
            return Err(Denial::Source(
                super::super::SignalDurableSourceDenial::ForeignBasis,
            ));
        }
        let admission = owner
            .admit()
            .map_err(map_advance_admission_denial)
            .map_err(Denial::Mutation)?;
        let branch = expected.owner_branch_id();
        let cell = owner
            .lookup_cell(&admission, branch)
            .map_err(|denial| map_advance_registry_denial(denial, branch))
            .map_err(Denial::Mutation)?;
        cell.with_live_input_state(&admission, expected, |cell| {
            {
                // A candidate already prepared may replace these roots. A
                // later registration must wait for this cell before staging.
                let table = state.tasks.try_lock().map_err(|cause| match cause {
                    std::sync::TryLockError::WouldBlock => Denial::Medium(
                        crate::durability::SignalDurableMediumDenial::PublicationBusy,
                    ),
                    std::sync::TryLockError::Poisoned(_) => Denial::PublicationStatePoisoned,
                })?;
                if let Some(original) = table.branches.get(&branch) {
                    return Err(Denial::BranchReserved {
                        original: *original,
                    });
                }
            }
            apply(cell).map_err(|error| {
                Denial::Mutation(
                    crate::branch::SignalBranchAdvanceDenial::MutationFailedNoMovement { error },
                )
            })
        })
        .map_err(Denial::Mutation)?
    }
}
