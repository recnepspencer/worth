//! Reinstall branch closure at its exact recovered reference.
use super::*;
use crate::branch::ProductBranchObservation;

pub(super) fn reconcile_branch_closure<D, I, E, Ctx, T>(
    root: &RuntimeWorldOwnerRoot<D, I, E, Ctx, T>,
    observation: &ProductBranchObservation,
    archived: bool,
) -> Result<(), Denial>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    let occurrence = observation.lifecycle_incarnation();
    if archived {
        let cell = root
            .state
            .branches
            .branch_cell_by_lifecycle(occurrence)
            .ok_or(Denial::BranchLineage)?;
        let (permit, _) = cell
            .begin_durable_retirement()
            .map_err(|_| Denial::BranchLineage)?;
        permit
            .finalize_archive()
            .map_err(|_| Denial::BranchLineage)?;
    } else {
        let (cell, retirement) = root
            .state
            .branches
            .retire_readmitted_by_lifecycle(occurrence)
            .map_err(|_| Denial::BranchLineage)?;
        drop(cell);
        drop(retirement);
    }
    Ok(())
}
