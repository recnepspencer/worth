//! Release the exact blocked branch and cancel only the unstarted suffix.
use super::{
    BranchSetAdoption, OwnerCleanupRetirements, Recovery, RecoveryRelease, RecoveryReleaseFailure,
    WorthQueryBranchSetAdoptionCancellation, WorthQueryPreparedBranchSetAdoption,
    WorthQueryPrimaryGraphApplicationRuntime,
};
use worth_query_installation::facade::ApplicationSchema;
impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn release_branch_set_adoption_recovery(
        &self,
        recovery: Recovery<BranchSetAdoption>,
        minimum_age_ticks: u64,
    ) -> Result<RecoveryRelease<BranchSetAdoption>, RecoveryReleaseFailure<BranchSetAdoption>> {
        let mut retirements = OwnerCleanupRetirements::default();
        let host = worth_execution::SerialRequest::from_memory(
            worth_execution::SerialMemoryBudget::new(None),
            worth_execution::CancellationToken::new(),
            None,
        );
        let (branch, adoption, recovery) = recovery.into_parts();
        match self.release_branch_adoption_custody(
            &worth_execution::ExecutionRequest::serial(&host),
            &mut retirements,
            recovery,
            minimum_age_ticks,
        ) {
            Ok(release) => Ok(RecoveryRelease::new((
                cancel_unstarted(adoption),
                release.into_custody(),
            ))),
            Err(failure) => Err(failure.map_scope(
                (branch, adoption),
                |(branch, adoption), recovery| {
                    Recovery::<BranchSetAdoption>::retained(branch, adoption, recovery)
                },
                |(_, adoption), ()| cancel_unstarted(adoption),
            )),
        }
    }
}

fn cancel_unstarted(
    adoption: WorthQueryPreparedBranchSetAdoption,
) -> WorthQueryBranchSetAdoptionCancellation {
    WorthQueryBranchSetAdoptionCancellation {
        cancelled_branch_count: adoption.pending.len() + 1,
        progress: adoption.progress,
        total_selection_work_units: adoption.total_selection_work_units,
    }
}
