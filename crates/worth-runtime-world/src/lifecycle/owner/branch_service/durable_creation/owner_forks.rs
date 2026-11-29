//! Home-specific owner bindings for the shared branch creation fork sequence.
use super::super::creation::execution::forks::RelationalForkFailure;
use super::super::creation_forks::CreatedComponentFork;
use super::*;
use crate::branch::ComponentBranchTarget;
use crate::publication::durable_signal::WorldDurableSignalProgress;
use crate::publication::{RelationalAttemptProgress, SignalAttemptProgress};

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    /// Seal Signal's original before Native can move. This performs no physical I/O.
    pub(in crate::lifecycle::owner::branch_service) fn seal_durable_creation_signal(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        body: &mut WorldDurableCreationCustody,
        cancellation: &RuntimeWorldCancellationToken,
    ) -> Result<Option<SignalAttemptProgress>, RuntimeWorldBranchAdmissionDenial> {
        use RuntimeWorldBranchAdmissionDenial as Denial;
        if let Some(prepared) = body.signal_prepared.take() {
            let attachment = match &self.state.signal {
                crate::lifecycle::signal_services::RuntimeWorldSignalServices::Authored(actual) => {
                    actual
                }
                crate::lifecycle::signal_services::RuntimeWorldSignalServices::Memory {
                    ..
                } => unreachable!("Home admission"),
            };
            // An unwind retains the original intent and prevents a second begin.
            body.phase = CreationPhase::ReopenRequired;
            let task = match prepared.begin(
                *execution,
                body.permit.as_ref().expect("ACK source"),
                &attachment.issuer,
                cancellation.signal_token(),
            ) {
                Ok(task) => task,
                Err(actual) => {
                    body.preparation_denial = Some(actual);
                    return Err(Denial::OwnerUnavailable);
                }
            };
            let task = body
                .signal_backing
                .take()
                .expect("prepaid task")
                .retain(task);
            let progress = SignalAttemptProgress::unresolved(task.clone());
            body.signal_task = Some(task);
            body.phase = CreationPhase::Owners;
            return Ok(Some(progress));
        }
        Ok(None)
    }

    pub(in crate::lifecycle::owner::branch_service) fn fork_durable_creation_relational(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        body: &mut WorldDurableCreationCustody,
    ) -> Result<Option<CreatedComponentFork<RelationalAttemptProgress>>, RelationalForkFailure>
    {
        use RuntimeWorldBranchAdmissionDenial as Denial;
        if let (Some(target), Some(source)) = (body.native_target.take(), body.native_source.take())
        {
            body.phase = CreationPhase::ReopenRequired;
            let Some(association) = body.native_caller.take() else {
                return Err(Denial::OwnerUnavailable.into());
            };
            let port = self.state.relational_services().fork_port();
            use super::state::DurableCreationNativeSource as Source;
            let actual = match source {
                Source::Current(source) => {
                    port.fork_reserved_associated_with_basis(execution, target, source, association)
                }
                Source::Retained(source) => port.fork_reserved_associated_retained_with_basis(
                    execution,
                    target,
                    source,
                    association,
                ),
            };
            match actual {
                Ok(actual) => {
                    let (outcome, basis, proof) = actual.into_parts();
                    let target = outcome.target_identity().branch_id().clone();
                    let identity = outcome.target_identity().clone();
                    body.native_original = Some(proof.consume(|actual| actual));
                    body.phase = CreationPhase::Owners;
                    return Ok(Some(CreatedComponentFork {
                        progress: RelationalAttemptProgress::forked(outcome, basis),
                        custody: body.native_custody.take(),
                        target: ComponentBranchTarget::Relational { target, identity },
                    }));
                }
                Err(worth_relational::facade::branch::RelationalBranchTransitionStop::DurabilityUnresolved(original)) => {
                    return Err(RelationalForkFailure::Unresolved(original));
                }
                Err(worth_relational::facade::branch::RelationalBranchTransitionStop::Denied(_)
                    | worth_relational::facade::branch::RelationalBranchTransitionStop::RequestStopped(_)
                    | worth_relational::facade::branch::RelationalBranchTransitionStop::OriginalInputsStopped(_)) => return Err(Denial::OwnerUnavailable.into()),
            }
        }
        Ok(None)
    }
}

impl WorldDurableCreationCustody {
    pub(in crate::lifecycle::owner::branch_service) fn fork_durable_creation_signal(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        Option<CreatedComponentFork<SignalAttemptProgress>>,
        RuntimeWorldBranchAdmissionDenial,
    > {
        use RuntimeWorldBranchAdmissionDenial as Denial;
        let body = self;
        if let Some(task) = &body.signal_task {
            match task.drive(execution) {
                WorldDurableSignalProgress::Committed(actual) => {
                    let outcome = match actual.output.effect() {
                        worth_signal::facade::durability::SignalDurableOwnerEffect::Forked(
                            fork,
                        ) => fork.result(),
                        worth_signal::facade::durability::SignalDurableOwnerEffect::Advanced(_) => {
                            unreachable!("same fork task")
                        }
                    };
                    let reference = outcome
                        .retirement_reference()
                        .expect("owner-issued cleanup reference")
                        .clone();
                    let target = match body.plan.signal() {
                        crate::branch::SignalBranchCreationPlan::ForkExact { target } => {
                            target.clone()
                        }
                        crate::branch::SignalBranchCreationPlan::ReuseExact => {
                            unreachable!("only forks have a task")
                        }
                    };
                    return Ok(Some(CreatedComponentFork {
                        progress: SignalAttemptProgress::durable(actual),
                        custody: body.signal_custody.take(),
                        target: ComponentBranchTarget::Signal { target, reference },
                    }));
                }
                WorldDurableSignalProgress::Pending => return Err(Denial::OwnerUnavailable),
                WorldDurableSignalProgress::ProvenNoEffect
                | WorldDurableSignalProgress::Indeterminate => {
                    body.phase = CreationPhase::ReopenRequired;
                    return Err(Denial::OwnerUnavailable);
                }
            }
        }
        Ok(None)
    }
}
