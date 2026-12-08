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
    use crate::branch::ProductBranchPurpose;
    use crate::identity::readmission::readmit_incarnation;

    let branches = &root.state.branches;
    let readmit =
        |recorded| readmit_incarnation(root.owner_identity(), recorded).ok_or(Denial::ForeignOwner);
    if let Some(selected) = recovered.selected_root {
        branches
            .branch_cell_by_lifecycle(readmit(selected)?)
            .ok_or(Denial::BranchLineage)?;
    }
    let mut groups = root
        .state
        .adopted_groups
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    for (record, _) in recovered.navigations.values() {
        let WorldRecord::Navigated(step) = &record.record else {
            return Err(Denial::WrongJournal);
        };
        if let Some(label) = &step.group_label {
            groups.insert(
                step.selected.commit.ordinal(),
                crate::lifecycle::workspace_metadata::AdoptedWorkspaceGroup {
                    base: step.expected.commit.ordinal(),
                    label: Some(label.clone()),
                },
            );
        }
    }
    // The admitted journal is ordered and includes selections of roots
    // that have since been retired. Their creation records still own purpose.
    for (record, _) in recovered.root_adoptions.values() {
        let WorldRecord::RootAdopted {
            expected,
            selected,
            group_label,
            ..
        } = &record.record
        else {
            return Err(Denial::WrongJournal);
        };
        let selected_origin = recovered
            .branches
            .get(&selected.incarnation)
            .ok_or(Denial::BranchLineage)?;
        let workspace_predecessor = match &selected_origin.record().record {
            WorldRecord::BranchCreated(created)
                if created.intent.purpose
                    == (ProductBranchPurpose::WorkspaceGesture {
                        parent_ordinal: expected.incarnation.ordinal(),
                    }) =>
            {
                Some((readmit(expected.incarnation)?, expected.generation.get()))
            }
            _ => None,
        };
        if let Some(label) = group_label {
            groups.insert(
                selected.commit.ordinal(),
                crate::lifecycle::workspace_metadata::AdoptedWorkspaceGroup {
                    base: expected.commit.ordinal(),
                    label: (!label.is_empty()).then(|| label.clone()),
                },
            );
        }
        branches.install_root(
            readmit(selected.incarnation)?,
            true,
            workspace_predecessor,
            None,
        );
    }
    Ok(())
}
