//! Fund authorization preparation under its original execution request.
use worth_execution::{
    ExecutionMemoryReservation, ExecutionRequest, LeaseDenial, MapKernelContext,
};
use worth_relational_contracts::internal_port::execution::{
    denial::lease_denial, denial_cause::RelationalExecutionDenialCause as Cause,
    request_stage::checkpoint,
};

use super::{
    RelationalAuthorizationBudgetedObservationStop as Stop,
    RelationalAuthorizationObservationAdmission,
    RelationalAuthorizationObservationDenial as Denial,
};

pub(super) struct RequestAdmission<'a, 'stage, 'scope> {
    context: &'a mut MapKernelContext<'stage, 'scope>,
    memory: Option<ExecutionMemoryReservation>,
}

impl RelationalAuthorizationObservationAdmission for RequestAdmission<'_, '_, '_> {
    type Stop = Cause;

    fn prepare(&mut self, work: u64, preparation_bytes: u64) -> Result<(), Cause> {
        checkpoint(self.context, work)?;
        if preparation_bytes != 0
            && let Some(memory) = &mut self.memory
        {
            let bytes = memory
                .bytes()
                .checked_add(preparation_bytes)
                .ok_or(Cause::ChargedBytesOverflow)?;
            memory
                .resize(bytes)
                .map_err(|denial| lease_denial(LeaseDenial::MemoryExhausted(denial)))?;
        }
        Ok(())
    }
}

pub(super) fn with_request_admission<T>(
    execution: &ExecutionRequest<'_, '_>,
    observe: impl FnOnce(&mut RequestAdmission<'_, '_, '_>) -> Result<T, Stop<Cause>>,
) -> Result<T, Denial> {
    let (answer, _) = execution
        .run_native_with_checkpoint(|context| {
            let memory = execution
                .reserve_retained_memory_in_stage(context, 0)
                .map_err(|cause| Denial::Execution(cause.into()))?;
            observe(&mut RequestAdmission { context, memory }).map_err(observation_denial)
        })
        .map_err(|cause| Denial::Execution(cause.into()))?;
    answer
}

fn observation_denial(stop: Stop<Cause>) -> Denial {
    match stop {
        Stop::Execution(cause) | Stop::Admission(cause) => Denial::Execution(cause),
        Stop::Native(denial) => denial,
        Stop::AccountingOverflow => Denial::PreparationAccountingOverflow,
        Stop::ExactBasisRequired => Denial::SnapshotUnavailable,
    }
}
