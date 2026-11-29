use crate::branch::RuntimeWorldBranchAdmissionDenial;
use crate::publication::{
    CompositeAttemptProgress, ReservedBranchCreationAttempt, RuntimeWorldCancellationToken,
};
use crate::recovery::ProductUnpublishedCause;

use super::super::super::super::RuntimeWorldOwnerRoot;
use super::BranchCreationExecution;

/// How one post-Relational denial is named on both sides of the effect
/// boundary: the cause a retained record carries, and the admission denial the
/// caller sees when no owner moved.
pub(in crate::lifecycle::owner::branch_service) struct CreationDenialNaming {
    pub(in crate::lifecycle::owner::branch_service) cause: ProductUnpublishedCause,
    pub(in crate::lifecycle::owner::branch_service) denial: RuntimeWorldBranchAdmissionDenial,
}

/// A definite refusal remains an admission denial until the first owner effect.
pub(super) fn finish_creation<D, I, E, Ctx, T>(
    owner: &RuntimeWorldOwnerRoot<D, I, E, Ctx, T>,
    mut attempt: ReservedBranchCreationAttempt,
    result: Result<(), CreationDenialNaming>,
    cancellation: &RuntimeWorldCancellationToken,
) -> BranchCreationExecution
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    let progress = attempt.custody_mut().progress().retained_image();
    let denied = match result {
        Ok(()) => None,
        Err(naming) if progress.owner_effect_count() == 0 => {
            return BranchCreationExecution::NoEffect(naming.denial);
        }
        Err(naming) => Some(naming.cause),
    };
    attempt.begin_publication();
    let successor_basis =
        owner.issue_successor_basis_from_progress(&progress, attempt.source().basis());
    let cause = denied.or_else(|| {
        attempt.record_successor(successor_basis.clone());
        if cancellation.is_cancelled() {
            Some(ProductUnpublishedCause::CancellationAfterEffect)
        } else if !owner.successor_correspondence_is_valid(&successor_basis) {
            Some(ProductUnpublishedCause::CorrespondenceRebindRequired)
        } else {
            None
        }
    });
    if let Some(cause) = cause {
        let observed = if cause == ProductUnpublishedCause::StaleProductHead {
            owner.current_product_head_snapshot(attempt.source())
        } else {
            None
        };
        return BranchCreationExecution::ProductUnpublished(retain_creation_effects(
            attempt,
            progress,
            successor_basis,
            cause,
            observed,
        ));
    }
    BranchCreationExecution::Settled {
        attempt,
        progress,
        successor_basis,
    }
}

/// Retain a creation's performed forks. The plan match enforced here is the
/// creation plan; a creation can never satisfy a publication plan. Retention
/// is reached from a sibling denial, so the later owner leg is legitimately
/// untouched: only the legs that moved are held to their plan.
fn retain_creation_effects(
    attempt: ReservedBranchCreationAttempt,
    progress: CompositeAttemptProgress,
    successor_basis: crate::basis::AdmittedCompositeRuntimeWorldBasis,
    cause: ProductUnpublishedCause,
    observed: Option<crate::branch::ProductBranchReferenceSnapshot>,
) -> crate::recovery::ProductUnpublishedOwnerEffects {
    let parts = attempt.into_parts();
    let (_, owner_results) = progress
        .into_recovery_results()
        .expect("creation fork evidence is representable owner progress");
    assert!(
        owner_results.matches_partial_creation_plan(&parts.plan),
        "every retained creation effect must be the evidence its plan asked for"
    );
    let mut custody = parts.custody;
    custody.prepare_commit(successor_basis, &owner_results);
    custody.retain_creation(cause, observed)
}
