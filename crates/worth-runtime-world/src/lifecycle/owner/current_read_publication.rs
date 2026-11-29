//! One original publication's current control dependency, discharged at Native.
use crate::branch::{ProductBranchCurrentnessScope, ProductBranchObservation};
use crate::lifecycle::ports::RuntimeWorldObservationService;
use crate::publication::{
    CurrentProductReadDependencyDenial as Denial, NoEffectCause, NoEffectCompositePublication,
    ReservedCompositePublicationAttempt,
};
use worth_relational::facade::mvcc::{
    PreparedRelationalCommitCandidate, RelationalPublicationOutcome,
};

use super::RuntimeWorldOwnerRoot;

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    /// Admit the actual owner/cell before lowering. This establishes no
    /// currentness fact: that condition is checked at the actual Native effect.
    pub(super) fn admit_current_read_requirement(
        &self,
        current: &ProductBranchObservation,
        expected: &ProductBranchObservation,
    ) -> Result<(), NoEffectCompositePublication> {
        drop(self.current_read_scope(current).map_err(|denial| {
            NoEffectCompositePublication::new(
                NoEffectCause::CurrentReadDependency(denial),
                Some(expected.clone()),
            )
        })?);
        Ok(())
    }

    pub(super) fn publish_relational_with_current_read(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        attempt: &mut ReservedCompositePublicationAttempt,
        candidate: PreparedRelationalCommitCandidate,
        cancellation: &crate::publication::RuntimeWorldCancellationToken,
    ) -> Result<RelationalPublicationOutcome, NoEffectCause> {
        let port = self.state.relational_services().publication_port();
        let Some(current) = attempt.plan().relational().current_read() else {
            return Ok(port.compare_and_publish(execution, candidate));
        };
        let scope = self
            .current_read_scope(current)
            .map_err(NoEffectCause::CurrentReadDependency)?;
        let expected_head = attempt.expected_head();
        let cutoff = crate::publication::ProductMovementCutoff::new(
            cancellation,
            &self.state.clock,
            attempt.deadline(),
        );
        let pre_lock_stop = || -> Result<(), NoEffectCause> {
            if cancellation
                .check(crate::publication::RuntimeWorldCancellationBoundary::BeforeFirstOwnerEffect)
                .is_err()
            {
                return Err(NoEffectCause::CancelledBeforeEffect);
            }
            if !self.current_product_head_is(expected_head) {
                return Err(NoEffectCause::StaleExpectedProductHead);
            }
            Ok(())
        };
        // Native prepares its companion before World acquires the currentness
        // guard. The final cutoff runs under that guard before Native moves.
        let scoped = match port.with_prepared_memory_cutover(execution, candidate, |cutover| {
            pre_lock_stop()?;
            scope.perform_memory_publication(cutover, &cutoff)
        }) {
            Ok(scoped) => scoped,
            Err(outcome) => return Ok(outcome),
        };
        let (guarded, publication) = scoped.into_parts();
        match publication {
            Some(outcome) => Ok(outcome),
            None => Err(guarded.expect_err("guarded cutover returned no Native outcome")),
        }
    }

    fn current_read_scope<'selected>(
        &self,
        current: &'selected ProductBranchObservation,
    ) -> Result<ProductBranchCurrentnessScope<'selected>, Denial> {
        self.admit_product_branch_currentness(current)
            .map_err(Denial::Branch)
    }
}
