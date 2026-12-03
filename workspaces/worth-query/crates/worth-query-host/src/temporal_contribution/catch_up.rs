mod classification;
mod occurrence_refusal;
mod types;

use worth_execution::ExecutionRequest;
use worth_query_execution::facade::{
    primary_graph::{
        WorthQueryConditionalClockHandle, WorthQueryConditionalClockObservationOutcome,
        WorthQueryGranularInvalidationDeliveryBatch, WorthQueryPrimaryGraphApplicationRuntime,
    },
    product::WorthQueryProductBranch,
};
use worth_query_installation::facade::{
    ApplicationSchema, WorthQueryClockCoordinate, WorthQueryNamedClock,
};

use super::{
    clock::WorthQueryDesktopClockHandle, home_binding::WorthQueryDesktopTemporalHomeBinding,
};
use classification::{
    classify_advancement_stop, classify_branch_stop, classify_clock_port_denial,
    classify_observation_failure, classify_work_ceiling_denial, CatchUpAccumulator,
};

pub use occurrence_refusal::{
    WorthQueryTemporalOccurrenceRefusal, WorthQueryTemporalOccurrenceRefusalKind,
};
pub use types::{
    WorthQueryTemporalCatchUpClockStop, WorthQueryTemporalCatchUpDenial,
    WorthQueryTemporalCatchUpPolicy, WorthQueryTemporalCatchUpReport,
    WorthQueryTemporalCatchUpStatus, MAX_TEMPORAL_CATCH_UP_STEPS,
};

/// Validates that `desktop_clock` shares underlying source state with `binding`,
/// advances it monotonically to `target_now`, and pumps due timed intents under
/// `execution` and `policy`.
#[allow(clippy::too_many_arguments)]
pub fn pump_temporal_catch_up_until<Schema, Binding>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    branch: WorthQueryProductBranch,
    binding: &Binding,
    desktop_clock: &WorthQueryDesktopClockHandle<Binding::Clock>,
    target_now: WorthQueryClockCoordinate<Binding::Clock>,
    execution: &ExecutionRequest<'_, '_>,
    policy: WorthQueryTemporalCatchUpPolicy,
) -> Result<WorthQueryTemporalCatchUpReport<Binding::Clock>, WorthQueryTemporalCatchUpDenial>
where
    Schema: ApplicationSchema + 'static,
    Binding: WorthQueryDesktopTemporalHomeBinding<Schema>,
{
    pump_until(
        runtime,
        branch,
        binding,
        desktop_clock,
        target_now,
        execution,
        policy,
        || Ok(()),
        None::<&mut fn(_)>,
    )
}

/// Streaming variant of [`pump_temporal_catch_up_until`] forwarding every
/// non-empty [`WorthQueryGranularInvalidationDeliveryBatch`] to `on_invalidations`
/// immediately with O(1) accumulator memory.
#[allow(clippy::too_many_arguments)]
pub fn pump_temporal_catch_up_until_observing<Schema, Binding>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    branch: WorthQueryProductBranch,
    binding: &Binding,
    desktop_clock: &WorthQueryDesktopClockHandle<Binding::Clock>,
    target_now: WorthQueryClockCoordinate<Binding::Clock>,
    execution: &ExecutionRequest<'_, '_>,
    policy: WorthQueryTemporalCatchUpPolicy,
    on_invalidations: impl FnMut(WorthQueryGranularInvalidationDeliveryBatch),
) -> Result<WorthQueryTemporalCatchUpReport<Binding::Clock>, WorthQueryTemporalCatchUpDenial>
where
    Schema: ApplicationSchema + 'static,
    Binding: WorthQueryDesktopTemporalHomeBinding<Schema>,
{
    let mut on_invalidations = on_invalidations;
    pump_until(
        runtime,
        branch,
        binding,
        desktop_clock,
        target_now,
        execution,
        policy,
        || Ok(()),
        Some(&mut on_invalidations),
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn pump_until<Schema, Binding, Sink>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    branch: WorthQueryProductBranch,
    binding: &Binding,
    desktop_clock: &WorthQueryDesktopClockHandle<Binding::Clock>,
    target_now: WorthQueryClockCoordinate<Binding::Clock>,
    execution: &ExecutionRequest<'_, '_>,
    policy: WorthQueryTemporalCatchUpPolicy,
    readmit_step: impl FnMut() -> Result<(), WorthQueryTemporalCatchUpDenial>,
    sink: Option<&mut Sink>,
) -> Result<WorthQueryTemporalCatchUpReport<Binding::Clock>, WorthQueryTemporalCatchUpDenial>
where
    Schema: ApplicationSchema + 'static,
    Binding: WorthQueryDesktopTemporalHomeBinding<Schema>,
    Sink: FnMut(WorthQueryGranularInvalidationDeliveryBatch),
{
    if !binding.desktop_clock().shares_state_with(desktop_clock) {
        return Err(WorthQueryTemporalCatchUpDenial::ForeignClockHandle);
    }
    pump_loop(
        runtime,
        branch,
        binding.clock_handle(),
        execution,
        policy,
        readmit_step,
        Some(|| {
            desktop_clock
                .advance_to(target_now)
                .map_err(WorthQueryTemporalCatchUpDenial::ClockAdvance)
        }),
        sink,
    )
}

/// Pumps due timed intents from the currently installed named clock source
/// under bounded `execution` (`Work`/`Memory`/`Cancellation`) and `policy`
/// (`max_steps`), retaining any non-empty granular invalidation batches on the
/// returned report.
pub fn pump_temporal_catch_up<Schema, Node, Clock>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    branch: WorthQueryProductBranch,
    clock_handle: &WorthQueryConditionalClockHandle<Schema, Node, Clock>,
    execution: &ExecutionRequest<'_, '_>,
    policy: WorthQueryTemporalCatchUpPolicy,
) -> Result<WorthQueryTemporalCatchUpReport<Clock>, WorthQueryTemporalCatchUpDenial>
where
    Schema: ApplicationSchema + 'static,
    Clock: WorthQueryNamedClock,
{
    pump_loop(
        runtime,
        branch,
        clock_handle,
        execution,
        policy,
        || Ok(()),
        None::<fn() -> _>,
        None::<&mut fn(_)>,
    )
}

/// Streaming variant of [`pump_temporal_catch_up`] delivering each step's
/// non-empty granular invalidation batch directly to `on_invalidations`.
pub fn pump_temporal_catch_up_observing<Schema, Node, Clock>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    branch: WorthQueryProductBranch,
    clock_handle: &WorthQueryConditionalClockHandle<Schema, Node, Clock>,
    execution: &ExecutionRequest<'_, '_>,
    policy: WorthQueryTemporalCatchUpPolicy,
    mut on_invalidations: impl FnMut(WorthQueryGranularInvalidationDeliveryBatch),
) -> Result<WorthQueryTemporalCatchUpReport<Clock>, WorthQueryTemporalCatchUpDenial>
where
    Schema: ApplicationSchema + 'static,
    Clock: WorthQueryNamedClock,
{
    pump_loop(
        runtime,
        branch,
        clock_handle,
        execution,
        policy,
        || Ok(()),
        None::<fn() -> _>,
        Some(&mut on_invalidations),
    )
}

#[allow(clippy::too_many_arguments)]
fn pump_loop<Schema, Node, Clock, Sink>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    branch: WorthQueryProductBranch,
    clock_handle: &WorthQueryConditionalClockHandle<Schema, Node, Clock>,
    execution: &ExecutionRequest<'_, '_>,
    policy: WorthQueryTemporalCatchUpPolicy,
    mut readmit_step: impl FnMut() -> Result<(), WorthQueryTemporalCatchUpDenial>,
    mut advance: Option<impl FnOnce() -> Result<(), WorthQueryTemporalCatchUpDenial>>,
    mut sink: Option<&mut Sink>,
) -> Result<WorthQueryTemporalCatchUpReport<Clock>, WorthQueryTemporalCatchUpDenial>
where
    Schema: ApplicationSchema + 'static,
    Clock: WorthQueryNamedClock,
    Sink: FnMut(WorthQueryGranularInvalidationDeliveryBatch),
{
    let mut state = CatchUpAccumulator::<Clock>::new();
    if let Err(denial) = execution.consult() {
        return Ok(state.finish(classify_work_ceiling_denial(&denial), true));
    }

    for step in 0..policy.max_steps().get() {
        if let Err(denial) = execution.consult() {
            return Ok(state.finish(classify_work_ceiling_denial(&denial), true));
        }
        let selected = match runtime.with_execution_request_advancement(*execution, |phase| {
            runtime.on_branch(branch).select(&phase)
        }) {
            Ok(Ok(selected)) => selected,
            Ok(Err(denial)) => {
                if let Some(status) = classify_branch_stop(&denial) {
                    return Ok(state.finish(status, true));
                }
                let refusal = WorthQueryTemporalCatchUpDenial::BranchSelection(denial);
                if step != 0 || state.has_progress_or_batches() {
                    return Ok(state.finish(
                        WorthQueryTemporalCatchUpStatus::StepRefused(Box::new(refusal)),
                        true,
                    ));
                }
                return Err(refusal);
            }
            Err(denial) => {
                if let Some(status) = classify_advancement_stop(&denial) {
                    return Ok(state.finish(status, true));
                }
                let refusal = WorthQueryTemporalCatchUpDenial::Advancement(denial);
                if step != 0 || state.has_progress_or_batches() {
                    return Ok(state.finish(
                        WorthQueryTemporalCatchUpStatus::StepRefused(Box::new(refusal)),
                        true,
                    ));
                }
                return Err(refusal);
            }
        };
        let mut port = match selected.conditional_clock(execution, clock_handle) {
            Ok(port) => port,
            Err(denial) => {
                if matches!(denial.kind(), worth_query_execution::facade::primary_graph::WorthQueryConditionalClockObservationDenialKind::SharedForkSignalBasis) {
                    return Err(WorthQueryTemporalCatchUpDenial::SharedForkSignalBasis);
                }
                if let Some(status) = classify_clock_port_denial(&denial) {
                    return Ok(state.finish(status, true));
                }
                let refusal = WorthQueryTemporalCatchUpDenial::ClockPort(denial);
                if step != 0 || state.has_progress_or_batches() {
                    return Ok(state.finish(
                        WorthQueryTemporalCatchUpStatus::StepRefused(Box::new(refusal)),
                        true,
                    ));
                }
                return Err(refusal);
            }
        };
        if let Err(refusal) = readmit_step() {
            if step == 0 {
                return Err(refusal);
            }
            return Ok(state.finish(
                WorthQueryTemporalCatchUpStatus::StepRefused(Box::new(refusal)),
                true,
            ));
        }
        if let Some(advance) = advance.take() {
            if let Err(denial) = execution.consult() {
                return Ok(state.finish(classify_work_ceiling_denial(&denial), true));
            }
            advance()?;
        }
        let observation = port.observe_deltas(execution, |batch| {
            if let Some(callback) = sink.as_deref_mut() {
                callback(batch);
            } else {
                state.retain_invalidation_batch(batch);
            }
        });
        match observation {
            WorthQueryConditionalClockObservationOutcome::Accepted(receipt)
            | WorthQueryConditionalClockObservationOutcome::Duplicate(receipt) => {
                let step_outcome = state.record_receipt(&receipt);
                let has_more_work = receipt.due_work_remaining()
                    || receipt.authoritative_work_remaining()
                    || receipt.retained_eligible_wake_count() > 0
                    || receipt.retained_deferred_wake_count() > 0
                    || receipt.retained_failed_wake_count() > 0
                    || step_outcome.retry_product_stale;
                if let Some(stop_status) = step_outcome.stop_status {
                    return Ok(state.finish(stop_status, true));
                }
                if !has_more_work {
                    return Ok(state.finish(WorthQueryTemporalCatchUpStatus::CaughtUp, false));
                }
                if step + 1 >= policy.max_steps().get() {
                    return Ok(
                        state.finish(WorthQueryTemporalCatchUpStatus::StepLimitReached, true)
                    );
                }
            }
            WorthQueryConditionalClockObservationOutcome::Stale => {
                return Ok(state.finish(
                    WorthQueryTemporalCatchUpStatus::ClockStopped(
                        WorthQueryTemporalCatchUpClockStop::Stale,
                    ),
                    true,
                ));
            }
            WorthQueryConditionalClockObservationOutcome::Reordered => {
                return Ok(state.finish(
                    WorthQueryTemporalCatchUpStatus::ClockStopped(
                        WorthQueryTemporalCatchUpClockStop::Reordered,
                    ),
                    true,
                ));
            }
            WorthQueryConditionalClockObservationOutcome::Closed => {
                return Ok(state.finish(
                    WorthQueryTemporalCatchUpStatus::ClockStopped(
                        WorthQueryTemporalCatchUpClockStop::Closed,
                    ),
                    true,
                ));
            }
            WorthQueryConditionalClockObservationOutcome::Failed(failure) => {
                return Ok(state.finish(classify_observation_failure(failure), true));
            }
        }
    }

    Ok(state.finish(WorthQueryTemporalCatchUpStatus::StepLimitReached, true))
}
