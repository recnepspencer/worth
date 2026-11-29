use crate::branch::{
    RelationalBranchCreationPlan, RuntimeWorldBranchAdmissionDenial, SignalBranchCreationPlan,
};
use crate::publication::{
    RelationalAttemptProgress, ReservedBranchCreationAttempt, RuntimeWorldCancellationToken,
    SignalAttemptProgress,
};

use super::super::super::super::RuntimeWorldOwnerRoot;
use super::super::super::{creation_forks::CreatedComponentFork, native_fork_denial};
use crate::branch::ComponentBranchTarget;

use worth_relational::facade::branch::{RelationalBranchTransitionStop, RelationalForkDenial};

/// Distinguish definite refusal from a fork that may already be durable.
pub(in crate::lifecycle::owner::branch_service) enum RelationalForkFailure {
    Denied(RuntimeWorldBranchAdmissionDenial),
    Unresolved(worth_relational::facade::durability::RelationalDurabilityUnresolved),
}

impl From<RuntimeWorldBranchAdmissionDenial> for RelationalForkFailure {
    fn from(denial: RuntimeWorldBranchAdmissionDenial) -> Self {
        Self::Denied(denial)
    }
}

/// Ask the Relational owner for the exact destination this plan named, from a
/// source Runtime World observes for itself and proves is still the admitted
/// one. Custody is recorded only after the owner reports the branch exists.
pub(in crate::lifecycle::owner::branch_service) fn fork_relational<D, I, E, Ctx, T>(
    owner: &RuntimeWorldOwnerRoot<D, I, E, Ctx, T>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    attempt: &mut ReservedBranchCreationAttempt,
) -> Result<Option<CreatedComponentFork<RelationalAttemptProgress>>, RelationalForkFailure>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    let target = match attempt.plan().relational() {
        RelationalBranchCreationPlan::ReuseExact => return Ok(None),
        RelationalBranchCreationPlan::ForkExact { target } => target.clone(),
    };
    // Observing the fork source is already Relational-owner-facing work, so the
    // contact is charged before it, not after the fork returns: a denial from
    // any of this leg's port calls still cost the owner one contact.
    attempt.counters_mut().record_relational_owner_contact();
    let retained = match attempt.plan().source_kind() {
        crate::branch::BranchCreationSourceKind::Current => None,
        crate::branch::BranchCreationSourceKind::Retained => Some(
            attempt
                .take_retained_native()
                .expect("one retained source is consumed by its owner leg"),
        ),
    };
    let source = if retained.is_none() {
        Some(owner.observe_creation_native_source(attempt.source())?)
    } else {
        None
    };
    let custody = attempt
        .take_relational_custody()
        .ok_or(RuntimeWorldBranchAdmissionDenial::CustodyCapacityExhausted)?;
    let fork_port = owner.state.relational_services().fork_port();
    let reservation = fork_port
        .reserve_fork_target(target.clone())
        .map_err(|denial| native_fork_denial::admission_denial(&denial))?;
    let (fork, target_basis) = match retained {
        Some(retained) => {
            fork_port.fork_reserved_retained_with_basis(execution, reservation, retained)
        }
        None => fork_port.fork_reserved_with_basis(
            execution,
            reservation,
            source.expect("current receiver observed its exact source"),
        ),
    }
    .map_err(relational_fork_stop)?;
    let target_identity = fork.target_identity().clone();
    Ok(Some(CreatedComponentFork {
        progress: RelationalAttemptProgress::forked(fork, target_basis),
        custody: Some(custody),
        target: ComponentBranchTarget::Relational {
            target,
            identity: target_identity,
        },
    }))
}

/// Ask the Signal owner for the exact destination this plan named. The
/// reservation and the fork both run under the Runtime World token's own
/// Signal token; no detached cancellation source exists on this path.
pub(in crate::lifecycle::owner::branch_service) fn fork_signal<D, I, E, Ctx, T>(
    owner: &RuntimeWorldOwnerRoot<D, I, E, Ctx, T>,
    attempt: &mut ReservedBranchCreationAttempt,
    cancellation: &RuntimeWorldCancellationToken,
) -> Result<Option<CreatedComponentFork<SignalAttemptProgress>>, RuntimeWorldBranchAdmissionDenial>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    let target = match attempt.plan().signal() {
        SignalBranchCreationPlan::ReuseExact => return Ok(None),
        SignalBranchCreationPlan::ForkExact { target } => target.clone(),
    };
    attempt.counters_mut().record_signal_owner_contact();
    let custody = attempt
        .take_signal_custody()
        .ok_or(RuntimeWorldBranchAdmissionDenial::CustodyCapacityExhausted)?;
    let services = owner
        .state
        .signal
        .memory_services()
        .ok_or(RuntimeWorldBranchAdmissionDenial::HomeCreationRequestRequired)?;
    let mutation_port = services.mutation_port();
    let reservation = mutation_port
        .reserve_fork_exact(target.clone(), attempt.source().basis().signal_basis())
        .map_err(|denial| signal_fork_failure(&denial))?;
    #[cfg(test)]
    super::boundary_control::pause_at_signal_fork_cutoff(owner.owner_identity());
    let fork = mutation_port
        .fork_reserved_exact(reservation, cancellation.signal_token())
        .map_err(|denial| signal_fork_failure(&denial))?;
    // SignalBranchForkReservation::consume_for returns only owner_issued
    // outcomes, whose required retirement reference it obtains before return.
    // This owner-service path never uses Signal's unowned fork constructor.
    let retirement_reference = fork
        .retirement_reference()
        .expect("Runtime World forks through the owner service that issues cleanup authority")
        .clone();
    Ok(Some(CreatedComponentFork {
        progress: SignalAttemptProgress::forked(fork),
        custody: Some(custody),
        target: ComponentBranchTarget::Signal {
            target,
            reference: retirement_reference,
        },
    }))
}

/// The Relational fork did not take effect live. A fork whose durable fate is
/// unknown is a possible durable effect, retained by World until reopening
/// resolves it. Only definite refusals become admission denials.
fn relational_fork_stop(
    stop: RelationalBranchTransitionStop<RelationalForkDenial>,
) -> RelationalForkFailure {
    use worth_execution::{MapKernelStop, WorkCeilingDenial};
    let denial = match stop {
        RelationalBranchTransitionStop::Denied(denial) => {
            return native_fork_denial::admission_denial(&denial).into()
        }
        RelationalBranchTransitionStop::RequestStopped(WorkCeilingDenial::Stopped(
            MapKernelStop::DeadlineElapsed,
        )) => RuntimeWorldBranchAdmissionDenial::DeadlineBeforeEffect,
        RelationalBranchTransitionStop::RequestStopped(WorkCeilingDenial::Stopped(_)) => {
            RuntimeWorldBranchAdmissionDenial::CancelledBeforeEffect
        }
        RelationalBranchTransitionStop::RequestStopped(_) => {
            RuntimeWorldBranchAdmissionDenial::OwnerUnavailable
        }
        RelationalBranchTransitionStop::OriginalInputsStopped(stop) => {
            return original_input_denial(stop).into();
        }
        RelationalBranchTransitionStop::DurabilityUnresolved(unresolved) => {
            return RelationalForkFailure::Unresolved(unresolved);
        }
    };
    denial.into()
}

fn signal_fork_failure(
    denial: &worth_signal::facade::branch::SignalBranchForkOperationDenial,
) -> RuntimeWorldBranchAdmissionDenial {
    match super::super::super::super::execution_service::map_fork_no_effect(denial) {
        crate::publication::NoEffectCause::CancelledBeforeEffect => {
            RuntimeWorldBranchAdmissionDenial::CancelledBeforeEffect
        }
        crate::publication::NoEffectCause::CapacityExhausted => {
            RuntimeWorldBranchAdmissionDenial::CapacityExhausted
        }
        _ => RuntimeWorldBranchAdmissionDenial::OwnerUnavailable,
    }
}

fn original_input_denial(
    stop: worth_relational::facade::durability::RelationalRecoveryStop,
) -> RuntimeWorldBranchAdmissionDenial {
    use worth_relational::facade::durability::RelationalRecoveryStop as Stop;
    match stop {
        Stop::Allocation(_) => RuntimeWorldBranchAdmissionDenial::CapacityExhausted,
        Stop::Durability(_) | Stop::AdmissionImage(_) => {
            RuntimeWorldBranchAdmissionDenial::OwnerUnavailable
        }
        Stop::Request(cause) => native_fork_denial::execution_denial(cause),
        Stop::Content(cause) => native_fork_denial::execution_denial(cause.into_execution_cause()),
    }
}
