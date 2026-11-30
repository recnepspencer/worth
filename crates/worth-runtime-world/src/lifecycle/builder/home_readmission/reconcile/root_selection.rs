//! Readmit the recorded serving-root selection against the installed cells.
use super::*;

pub(super) fn install_adopted_root<D, I, E, Ctx, T>(
    root: &RuntimeWorldOwnerRoot<D, I, E, Ctx, T>,
    recovered: &WorldRecoveredJournalState,
) -> Result<(), Denial>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    for served in &recovered.served_roots {
        let occurrence =
            crate::identity::readmission::readmit_incarnation(root.owner_identity(), *served)
                .ok_or(Denial::ForeignOwner)?;
        root.state.branches.mark_served_root(occurrence);
    }
    if let Some(selected) = recovered.selected_root {
        let occurrence =
            crate::identity::readmission::readmit_incarnation(root.owner_identity(), selected)
                .ok_or(Denial::ForeignOwner)?;
        let branches = &root.state.branches;
        branches
            .branch_cell_by_lifecycle(occurrence)
            .ok_or(Denial::BranchLineage)?;
        branches.install_root(occurrence, true);
    }
    Ok(())
}
