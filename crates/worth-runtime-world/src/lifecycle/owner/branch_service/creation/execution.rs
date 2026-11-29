use crate::basis::AdmittedCompositeRuntimeWorldBasis;
use crate::branch::RuntimeWorldBranchAdmissionDenial;
use crate::identity::{ProductBranchIdentity, ProductBranchIncarnation};
use crate::publication::{
    CompositeAttemptProgress, ReservedBranchCreationAttempt, RuntimeWorldCancellationToken,
};
use crate::recovery::{ProductUnpublishedCause, ProductUnpublishedOwnerEffects};

use super::super::super::RuntimeWorldOwnerRoot;

#[cfg(test)]
#[path = "execution/boundary_control.rs"]
mod boundary_control;
#[cfg(test)]
#[path = "execution/custody_tests.rs"]
mod custody_tests;
#[path = "execution/forks.rs"]
pub(in crate::lifecycle::owner::branch_service) mod forks;
#[cfg(test)]
#[path = "execution/owner_contact_tests.rs"]
mod owner_contact_tests;
#[path = "execution/terminal.rs"]
mod terminal;

use super::super::creation_forks::CreationOwnerForks;
pub(in crate::lifecycle::owner::branch_service) use terminal::CreationDenialNaming;

/// Where the two owner fork calls of one creation ended.
pub(super) enum BranchCreationExecution {
    NoEffect(RuntimeWorldBranchAdmissionDenial),
    ProductUnpublished(ProductUnpublishedOwnerEffects),
    Settled {
        attempt: ReservedBranchCreationAttempt,
        progress: CompositeAttemptProgress,
        successor_basis: AdmittedCompositeRuntimeWorldBasis,
    },
}

/// The destination identity the created custody records are keyed by. It is
/// issued before the first owner fork, so a performed fork is always
/// attributable to an exact product-branch occurrence.
pub(in crate::lifecycle::owner::branch_service) struct CreationDestination {
    pub(super) witness: std::sync::Arc<crate::branch::registry::ProductBranchInstallationWitness>,
    pub(in crate::lifecycle::owner::branch_service) branch: ProductBranchIdentity,
    pub(in crate::lifecycle::owner::branch_service) incarnation: ProductBranchIncarnation,
}

/// Run the Relational fork, then the Signal fork, in that fixed order. No
/// cross-owner lock is held across the two calls; the boundary between them is
/// rechecked exactly as a publication rechecks it.
pub(super) fn execute_creation<D, I, E, Ctx, T>(
    owner: &RuntimeWorldOwnerRoot<D, I, E, Ctx, T>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    mut attempt: ReservedBranchCreationAttempt,
    destination: &CreationDestination,
    cancellation: &RuntimeWorldCancellationToken,
) -> BranchCreationExecution
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    attempt.bind_destination(std::sync::Arc::clone(&destination.witness));
    attempt.begin_owner_execution();
    if let Err(denial) = owner.creation_execution_is_admissible(&attempt, cancellation) {
        return BranchCreationExecution::NoEffect(denial);
    }

    let forks = CreationOwnerForks::Memory {
        attempt: &mut attempt,
        destination,
    };
    let result = owner.drive_creation_forks(execution, forks, cancellation);
    terminal::finish_creation(owner, attempt, result, cancellation)
}

#[cfg(test)]
pub(in crate::lifecycle::owner::branch_service) fn pause_between_forks(
    owner: crate::identity::RuntimeWorldOwnerIdentity,
) {
    boundary_control::pause_between_creation_forks(owner);
}

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    fn admit_creation_source_lifecycle(
        &self,
        attempt: &ReservedBranchCreationAttempt,
    ) -> Result<(), RuntimeWorldBranchAdmissionDenial> {
        match attempt.plan().source_kind() {
            crate::branch::BranchCreationSourceKind::Current => {
                self.admit_source_head(attempt.source())
            }
            crate::branch::BranchCreationSourceKind::Retained => {
                self.admit_retained_source_lifecycle(attempt.source())
            }
        }
    }

    /// The last pre-effect recheck before the first owner fork. Nothing has
    /// moved yet, so every way this closes is a plain admission denial, and
    /// they are named apart because a displaced or retired source head is not
    /// an unavailable owner.
    fn creation_execution_is_admissible(
        &self,
        attempt: &ReservedBranchCreationAttempt,
        cancellation: &RuntimeWorldCancellationToken,
    ) -> Result<(), RuntimeWorldBranchAdmissionDenial> {
        if cancellation.is_cancelled() {
            return Err(RuntimeWorldBranchAdmissionDenial::CancelledBeforeEffect);
        }
        if self.deadline_expired(attempt.deadline()) {
            return Err(RuntimeWorldBranchAdmissionDenial::DeadlineBeforeEffect);
        }
        self.admit_creation_source_lifecycle(attempt)
    }

    /// The between-owners boundary for a creation. A denial here may already
    /// have moved the Relational owner, so the caller retains rather than
    /// discards. A cancelled or expired attempt is retained as cancellation
    /// after effect; a displaced or retired source head is retained as a
    /// stale product head, and the displaced one alone carries the head that
    /// won.
    pub(in crate::lifecycle::owner::branch_service) fn creation_boundary_gate(
        &self,
        attempt: &ReservedBranchCreationAttempt,
        cancellation: &RuntimeWorldCancellationToken,
    ) -> Result<(), terminal::CreationDenialNaming> {
        if cancellation.is_cancelled() {
            return Err(terminal::CreationDenialNaming {
                cause: ProductUnpublishedCause::CancellationAfterEffect,
                denial: RuntimeWorldBranchAdmissionDenial::CancelledBeforeEffect,
            });
        }
        if self.deadline_expired(attempt.deadline()) {
            return Err(terminal::CreationDenialNaming {
                cause: ProductUnpublishedCause::DeadlineAfterEffect,
                denial: RuntimeWorldBranchAdmissionDenial::DeadlineBeforeEffect,
            });
        }
        if let Err(denial) = self.admit_creation_source_lifecycle(attempt) {
            return Err(terminal::CreationDenialNaming {
                cause: ProductUnpublishedCause::StaleProductHead,
                denial,
            });
        }
        Ok(())
    }
}
