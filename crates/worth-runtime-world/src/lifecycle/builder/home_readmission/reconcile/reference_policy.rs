//! Reinstall each surviving reference's recorded protection and tag.
use super::*;

pub(super) fn install<D, I, E, Ctx, T>(
    root: &RuntimeWorldOwnerRoot<D, I, E, Ctx, T>,
    recovered: &WorldRecoveredJournalState,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<(), Denial>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    for (incarnation, policy) in recovered.replay_reference_policies(execution)? {
        let cell =
            crate::identity::readmission::readmit_incarnation(root.owner_identity(), incarnation)
                .and_then(|lifecycle| root.state.branches.branch_cell_by_lifecycle(lifecycle));
        match cell {
            Some(cell) => cell.restore_recorded_policy(policy),
            // The reference was retired after its policy was recorded.
            None if recovered.retired_branches.contains_key(&incarnation) => {}
            None => return Err(Denial::BranchLineage),
        }
    }
    Ok(())
}
