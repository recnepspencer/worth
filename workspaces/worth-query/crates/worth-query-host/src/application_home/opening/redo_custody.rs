//! Release redo pins made redundant by World before the Directory Home serves.
use std::num::NonZeroUsize;

use worth_execution::ExecutionRequest;
use worth_runtime_world::facade::{
    CompositeMergeBaseDenial, RuntimeWorldServiceDenial, WorkspaceCustodyMode,
};

use super::{DirectoryHome, HomeCustodyReadmissionDenial as Denial};

pub(super) fn reconcile(
    home: &DirectoryHome,
    request: &ExecutionRequest<'_, '_>,
) -> Result<(), Denial> {
    let custody = home.branch_custody();
    let tips = custody
        .recorded_redo_tips()
        .map_err(Denial::BranchCustody)?;
    if tips.is_empty() {
        return Ok(());
    }

    let world = home.world();
    let observations = world
        .observation_port()
        .observe_installed_product_branches(request)
        .map_err(Denial::WorkspaceRedoInventory)?;
    let branches = world.branch_port();
    let heads: std::collections::BTreeMap<_, _> = observations
        .branches()
        .iter()
        .map(|head| (head.lifecycle_incarnation().ordinal(), head))
        .collect();
    for (branch, tip) in tips {
        if let Some(&head) = heads.get(&branch)
            && head.selected_commit().ordinal() < tip.tip_commit
            && branches
                .branch_protection(head.lifecycle_incarnation())
                .map_err(Denial::WorkspaceRedoProtection)?
                .rules
                .custody_mode()
                == WorkspaceCustodyMode::Personal
        {
            match branches.observe_recorded_step(
                request,
                head,
                tip.tip_commit,
                NonZeroUsize::new(65_536).unwrap(),
            ) {
                Ok(_) => continue,
                Err(RuntimeWorldServiceDenial::Denied(
                    CompositeMergeBaseDenial::EmptyIntersection,
                )) => {}
                Err(cause) => return Err(Denial::WorkspaceRedoTarget(cause)),
            }
        }
        custody
            .release_redo_tip(request, branch)
            .map_err(Denial::BranchCustody)?;
    }
    Ok(())
}
