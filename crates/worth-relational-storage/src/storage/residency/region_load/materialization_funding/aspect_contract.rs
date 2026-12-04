//! Memory and work accounting for a cloned retained aspect contract.
use crate::execution::RelationalExecutionDenialCause as Cause;
use worth_foundational::facade::AspectContract;

pub fn retained_contract_bytes(
    contract: &AspectContract,
    request: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<u64, Cause> {
    charge_contract_work(request, 1)?;
    u64::try_from(contract.owned_retained_bytes()).map_err(|_| Cause::ChargedBytesOverflow)
}

fn charge_contract_work(
    request: &worth_execution::ExecutionRequest<'_, '_>,
    units: u64,
) -> Result<(), Cause> {
    let mut outcome = None;
    let handoff = request.run_native_with_checkpoint(|context| {
        outcome = Some(crate::execution::request_stage::checkpoint(context, units));
    });
    match (handoff, outcome) {
        (_, Some(Err(cause))) => Err(worth_execution::WorkCeilingDenial::Stopped(cause).into()),
        (Err(cause), _) => Err(cause.into()),
        (Ok(_), Some(Ok(()))) => Ok(()),
        (Ok(_), None) => unreachable!("completed contract charge executes its callback"),
    }
}
