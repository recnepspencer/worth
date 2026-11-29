//! Graceful handoff releases actual live clocks after retaining continuation data.
use super::WorthQueryInstalledTemporalOperation;
use crate::domain_computation::primary_graph::conditional_operation::signal_decision_reentry::ConditionalWakeProgress as Progress;
use crate::domain_computation::primary_graph::{
    WorthQueryHomeRetirementDenial as Denial, WorthQueryHomeRetirementOwner as Owner,
    WorthQueryPrimaryGraphApplicationRuntime,
};

impl<Binding, Reconstruction, Execution, Clock, Input>
    WorthQueryInstalledTemporalOperation<Binding, Reconstruction, Execution, Clock, Input>
{
    pub(super) fn handoff_to_home<Schema: worth_query_installation::facade::ApplicationSchema>(
        &mut self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        bridge: &crate::domain_computation::primary_graph::managed_bridge::conditional_execution::ConditionalExecutionOwner<'_>,
    ) -> Result<(), Denial> {
        for wake in self.retained_wakes.iter_mut().chain(
            self.inactive_bindings
                .values_mut()
                .flat_map(|binding| binding.retained_wakes.iter_mut()),
        ) {
            prepare_wake(request, runtime, wake)?;
        }
        if let (Some(affinity), Some(clock)) = (&self.active_affinity, &self.managed_clock) {
            release_clock(bridge, affinity, clock)?;
        }
        self.managed_clock = None;
        self.active_affinity = None;
        let inactive = self.inactive_bindings.keys().cloned().collect::<Vec<_>>();
        for key in inactive {
            if let Some(binding) = self.inactive_bindings.get(&key) {
                release_clock(bridge, &binding.affinity, &binding.managed_clock)?;
            }
            self.inactive_bindings.remove(&key);
        }
        self.retained_wakes.clear();
        self.inactive_bindings.clear();
        self.reconstructed_intents.clear();
        self.commit_watch = Default::default();
        Ok(())
    }
}

fn prepare_wake<Schema: worth_query_installation::facade::ApplicationSchema>(
    request: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    wake: &mut super::super::signal_decision_reentry::WorthQueryRetainedConditionalWake,
) -> Result<(), Denial> {
    use super::super::signal_decision_reentry::WorthQueryRetainedConditionalDecision as Decision;
    request.consult().map_err(Denial::Execution)?;
    if let Decision::Evaluated(_, Progress::CleanupRequired(cleanup)) = &mut wake.decision {
        cleanup.retry_for_home(request);
    }
    super::super::application_operation_reentry::durable_decision::flush_record(
        runtime, request, wake,
    )
    .map_err(Denial::ManagedCleanup)?;
    if let Decision::Evaluated(_, Progress::CleanupRequired(cleanup)) = &wake.decision
        && cleanup.pending_kind().is_some()
    {
        use crate::domain_computation::primary_graph::query_obligations::QueryObligationDenial;
        let identity = cleanup.obligation_identity().ok_or(Denial::ManagedCleanup(
            QueryObligationDenial::UnknownObligation,
        ))?;
        return Err(Denial::ManagedCleanup(
            QueryObligationDenial::CleanupReleaseUnrecorded { identity },
        ));
    }
    match &wake.decision {
        Decision::Evaluated(_, Progress::Eligible)
        | Decision::Evaluated(_, Progress::Suppressed)
        | Decision::Evaluated(_, Progress::Deferred)
        | Decision::Evaluated(_, Progress::Backpressured(_))
        | Decision::Evaluated(_, Progress::Committed(_))
        | Decision::Evaluated(_, Progress::AlreadyCommitted(_))
        | Decision::Evaluated(_, Progress::RetiredNoEffect) => Ok(()),
        Decision::Evaluated(_, Progress::Retryable(_))
        | Decision::Evaluated(_, Progress::CommitRetryable(_))
        | Decision::Evaluated(_, Progress::ProductStale(_)) => match wake.continuation_identity {
            Some(_) => Ok(()),
            None => Err(Denial::Unsupported(Owner::ConditionalRuntime)),
        },
        Decision::Evaluated(_, Progress::Indeterminate(_)) => {
            if wake.continuation_identity.is_some()
                || wake.original_retry_finish_confirmed == Some(true)
            {
                Ok(())
            } else {
                Err(Denial::Unsupported(Owner::ConditionalRuntime))
            }
        }
        Decision::Evaluated(_, Progress::CleanupRequired(cleanup)) => {
            if cleanup.logical_discharged() || wake.continuation_identity.is_some() {
                Ok(())
            } else {
                Err(Denial::Unsupported(Owner::ConditionalRuntime))
            }
        }
        // A refused or no-effect attempt committed nothing and owes no
        // cleanup; the next Home re-derives the still-due wake from the
        // clock, unless a durable continuation row must be consumed first.
        Decision::Evaluated(_, Progress::NoEffect(_))
        | Decision::Evaluated(_, Progress::TerminalFailure(_)) => {
            if retains_durable_continuation(runtime, wake) {
                Err(Denial::Unsupported(Owner::ConditionalRuntime))
            } else {
                Ok(())
            }
        }
        Decision::Evaluated(_, Progress::PreparationPending(_))
        | Decision::Evaluated(_, Progress::PreparationRefused(_))
        | Decision::Evaluated(_, Progress::ProductUnpublished(_, _))
        | Decision::Evaluated(_, Progress::ExecutionControlRetryable(_))
        | Decision::Evaluated(_, Progress::ControlStopped(_))
        | Decision::InterruptedDuringReentry
        | Decision::Failed(_) => Err(Denial::Unsupported(Owner::ConditionalRuntime)),
    }
}

fn retains_durable_continuation<Schema: worth_query_installation::facade::ApplicationSchema>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    wake: &super::super::signal_decision_reentry::WorthQueryRetainedConditionalWake,
) -> bool {
    wake.continuation_identity.is_some_and(|continuation| {
        runtime.installed_program_support().is_some_and(|support| {
            support
                .lifecycle()
                .retains_conditional_decision(&continuation.key)
        })
    })
}

fn release_clock(
    bridge: &crate::domain_computation::primary_graph::managed_bridge::conditional_execution::ConditionalExecutionOwner<'_>,
    affinity: &super::evaluation_affinity::WorthQueryConditionalEvaluationAffinity,
    clock: &worth_runtime_bridge::facade::BridgeManagedClockBinding,
) -> Result<(), Denial> {
    if !clock.is_live() {
        return Ok(());
    }
    bridge
        .with_view(affinity.signal_basis().signal_basis(), |view| {
            view.close_managed_clock(clock)
        })
        .map_err(|cause| Denial::ConditionalBinding(cause.kind()))?
        .map_err(|cause| Denial::ConditionalClock(cause.kind()))?;
    Ok(())
}
