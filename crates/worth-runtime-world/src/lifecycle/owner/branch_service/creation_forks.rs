//! World owns one Relational-then-Signal order for the two branch creation lanes.
use super::creation::execution::{
    forks::{fork_relational, fork_signal, RelationalForkFailure},
    CreationDenialNaming, CreationDestination,
};
use super::{RuntimeWorldOwnerRoot, WorldDurableCreationCustody};
use crate::branch::{
    ComponentBranchTarget, OwnerCreatedComponentCustodyRecord, ReservedCustodySlot,
    RuntimeWorldBranchAdmissionDenial as Denial,
};
use crate::publication::{
    ActiveAttemptCustody, CompositeAttemptProgress, RelationalAttemptProgress,
    ReservedBranchCreationAttempt, RuntimeWorldCancellationToken,
};
use crate::recovery::ProductUnpublishedCause as Cause;
use worth_execution::ExecutionRequest;

pub(super) enum CreationOwnerForks<'a> {
    Memory {
        attempt: &'a mut ReservedBranchCreationAttempt,
        destination: &'a CreationDestination,
    },
    Durable {
        custody: &'a mut ActiveAttemptCustody,
        body: &'a mut WorldDurableCreationCustody,
    },
}

pub(super) struct CreatedComponentFork<P> {
    pub(super) progress: P,
    pub(super) custody: Option<ReservedCustodySlot>,
    pub(super) target: ComponentBranchTarget,
}

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    pub(super) fn drive_creation_forks(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        mut forks: CreationOwnerForks<'_>,
        cancellation: &RuntimeWorldCancellationToken,
    ) -> Result<(), CreationDenialNaming> {
        let sealed = match &mut forks {
            CreationOwnerForks::Memory { .. } => None,
            CreationOwnerForks::Durable { body, .. } => self
                .seal_durable_creation_signal(execution, body, cancellation)
                .map_err(sibling_denial)?,
        };
        if let Some(signal) = sealed {
            forks.record(|progress| progress.set_signal(signal));
        }
        self.fork_creation_relational(execution, &mut forks)?;
        if let CreationOwnerForks::Memory { attempt, .. } = &forks {
            #[cfg(test)]
            super::creation::execution::pause_between_forks(self.owner_identity());
            self.creation_boundary_gate(attempt, cancellation)?;
        }
        let signal = match &mut forks {
            CreationOwnerForks::Memory { attempt, .. } => fork_signal(self, attempt, cancellation)
                .map_err(sibling_denial)?,
            CreationOwnerForks::Durable { body, .. } => body
                .fork_durable_creation_signal(execution)
                .map_err(sibling_denial)?,
        };
        if let Some(fork) = signal {
            forks.complete(fork, CompositeAttemptProgress::set_signal);
        }
        Ok(())
    }

    pub(super) fn fork_creation_relational(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        forks: &mut CreationOwnerForks<'_>,
    ) -> Result<(), CreationDenialNaming> {
        let outcome = match forks {
            CreationOwnerForks::Memory { attempt, .. } => fork_relational(self, execution, attempt),
            CreationOwnerForks::Durable { body, .. } => {
                self.fork_durable_creation_relational(execution, body)
            }
        };
        match outcome {
            Ok(Some(fork)) => forks.complete(fork, CompositeAttemptProgress::set_relational),
            Ok(None) => {}
            Err(RelationalForkFailure::Denied(denial)) => {
                return Err(sibling_denial(denial));
            }
            Err(RelationalForkFailure::Unresolved(original)) => {
                forks.record(|progress| {
                    progress
                        .set_relational(RelationalAttemptProgress::durability_unresolved(original))
                });
                return Err(CreationDenialNaming {
                    cause: Cause::RelationalDurabilityUnresolved,
                    denial: Denial::OwnerUnavailable,
                });
            }
        }
        Ok(())
    }
}

impl CreationOwnerForks<'_> {
    fn record(&mut self, update: impl FnOnce(&mut CompositeAttemptProgress)) {
        let custody = match self {
            Self::Memory { attempt, .. } => attempt.custody_mut(),
            Self::Durable { custody, .. } => custody,
        };
        let mut progress = custody.progress().retained_image();
        update(&mut progress);
        custody.record_progress(progress);
    }

    /// The slot was charged before owner contact. A retried durable fork can
    /// observe the same committed effect after its slot was already installed.
    fn complete<P>(
        &mut self,
        fork: CreatedComponentFork<P>,
        apply: impl FnOnce(&mut CompositeAttemptProgress, P),
    ) {
        self.record(|progress| apply(progress, fork.progress));
        if let Some(slot) = fork.custody {
            let (branch, incarnation) = match self {
                Self::Memory { destination, .. } => (&destination.branch, destination.incarnation),
                Self::Durable { body, .. } => body.destination(),
            };
            slot.install(OwnerCreatedComponentCustodyRecord::new(
                branch.clone(),
                incarnation,
                fork.target,
            ));
        }
    }
}

fn sibling_denial(denial: Denial) -> CreationDenialNaming {
    CreationDenialNaming {
        cause: if denial == Denial::CancelledBeforeEffect {
            Cause::CancellationAfterEffect
        } else {
            Cause::SiblingOwnerDenied
        },
        denial,
    }
}
