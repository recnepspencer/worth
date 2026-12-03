use std::ops::ControlFlow::{self, Break, Continue};
use worth_execution::ExecutionRequest;
use worth_foundational::FoundationalBranchTarget;

use crate::durability::data::recovery_errors::{DurabilityError, DurabilityErrorOwnerPort as _};
use crate::durability::data::recovery_stop::{account_work, RelationalRecoveryStop};
use crate::history::data::{BranchId, CommitId};
use crate::publication::patch::data::PatchStreamPosition;
use crate::storage::data::storage_unavailable::{
    RelationalStorageSubject, RelationalStorageUnavailable,
};

use super::HistorySubsystem;

pub(super) fn validate_branch_target_lineage(
    execution: &ExecutionRequest<'_, '_>,
    history: &HistorySubsystem,
    branch_id: &BranchId,
    target: &FoundationalBranchTarget<crate::branch::target::RelationalBranchTarget>,
    fork_source_branch_id: Option<&BranchId>,
    fork_provenance: Option<
        &crate::branch::reference::observation::RelationalBranchReferenceObservation,
    >,
) -> Result<(), RelationalRecoveryStop> {
    let FoundationalBranchTarget::Basis(target_basis) = target else {
        return Ok(());
    };
    let commit_id = CommitId(target_basis.selected_commit_id());
    let artifact = history.commit_artifact(commit_id).ok_or_else(|| {
        DurabilityError::corrupt_checkpoint(format!(
            "branch cell `{}` references missing commit artifact `{}`",
            branch_id.0, commit_id.0
        ))
    })?;
    if artifact.identity().authoring_branch() == branch_id {
        return Ok(());
    }
    let inherited_author = fork_source_branch_id.is_some_and(|source_branch_id| {
        branch_lineage_contains(
            history,
            source_branch_id,
            artifact.identity().authoring_branch(),
        )
    });
    if inherited_author
        && let Some(fork) = fork_provenance.and_then(|provenance| provenance.target().as_basis())
        && inherits_fork_commit(
            execution,
            history,
            CommitId(fork.selected_commit_id()),
            commit_id,
        )?
    {
        return Ok(());
    }
    Err(DurabilityError::corrupt_checkpoint(format!(
        "branch cell `{}` target commit `{}` belongs to foreign branch stream `{}`",
        branch_id.0,
        commit_id.0,
        artifact.identity().authoring_branch().0
    ))
    .into())
}

/// The inherited line ends at the immutable fork point. Navigation can
/// select an earlier first parent on that line. Each hop reads only a receipt,
/// without materializing cold commits or their roots. Parent ids decrease in
/// publication order, which also bounds the walk and rejects cycles.
fn inherits_fork_commit(
    execution: &ExecutionRequest<'_, '_>,
    history: &HistorySubsystem,
    mut fork_commit: CommitId,
    target: CommitId,
) -> Result<bool, RelationalRecoveryStop> {
    while fork_commit > target {
        account_work(execution, 1)?;
        let receipt = history
            .ledger
            .read()
            .try_catalog_receipt(fork_commit)
            .map_err(|cause| RelationalStorageUnavailable {
                subject: RelationalStorageSubject::Envelope(PatchStreamPosition(0)),
                cause,
            })?;
        let Some(parent) = receipt.and_then(|receipt| receipt.parents.first().copied()) else {
            return Ok(false);
        };
        if parent >= fork_commit {
            return Ok(false);
        }
        fork_commit = parent;
    }
    Ok(fork_commit == target)
}

pub(super) fn validate_target_authoring_lineage(
    history: &HistorySubsystem,
    source_branch_id: &BranchId,
    target: &FoundationalBranchTarget<crate::branch::target::RelationalBranchTarget>,
) -> Result<(), String> {
    let FoundationalBranchTarget::Basis(target) = target else {
        return Ok(());
    };
    let commit_id = CommitId(target.selected_commit_id());
    let artifact = history.commit_artifact(commit_id).ok_or_else(|| {
        format!(
            "branch cell `{}` references missing commit artifact `{}`",
            source_branch_id.0, commit_id.0
        )
    })?;
    if branch_lineage_contains(
        history,
        source_branch_id,
        artifact.identity().authoring_branch(),
    ) {
        return Ok(());
    }
    Err(format!(
        "fork provenance for `{}` selects foreign branch stream `{}`",
        source_branch_id.0,
        artifact.identity().authoring_branch().0
    ))
}

fn branch_lineage_contains(
    history: &HistorySubsystem,
    branch_id: &BranchId,
    candidate: &BranchId,
) -> bool {
    walk_fork_source_lineage(
        history,
        branch_id,
        candidate,
        || Ok::<_, std::convert::Infallible>(()),
        // Branch-target recovery also checks immutable commit provenance.
        |missing| Break(history.retired_branch_names().contains(missing)),
    )
    .unwrap_or(false)
}

impl HistorySubsystem {
    /// Check the exact fork-source lineage of a recovered index basis.
    /// For a missing cell, use the authenticated checkpoint's retired edge.
    /// This visits only branch metadata and charges each hop to the request.
    pub fn recovered_index_basis_inherits_scope(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        branch: &BranchId,
        scope: &BranchId,
        retired_fork_parent: &dyn Fn(&BranchId) -> Option<BranchId>,
    ) -> Result<bool, RelationalRecoveryStop> {
        walk_fork_source_lineage(
            self,
            branch,
            scope,
            || account_work(execution, 1),
            |missing| retired_fork_parent(missing).map_or(Break(false), Continue),
        )
    }
}

fn walk_fork_source_lineage<E>(
    history: &HistorySubsystem,
    branch_id: &BranchId,
    candidate: &BranchId,
    charge_visit: impl FnMut() -> Result<(), E>,
    missing_link: impl Fn(&BranchId) -> ControlFlow<bool, BranchId>,
) -> Result<bool, E> {
    let result = crate::history::access::ancestry_walk::walk_acyclic_chain(
        branch_id.clone(),
        &mut std::collections::BTreeSet::new(),
        charge_visit,
        |current| {
            if &current == candidate {
                return Ok(Break(true));
            }
            Ok(match history.branch_cell(&current) {
                Some(cell) => match cell.fork_source_branch_id() {
                    Some(parent) => Continue(parent),
                    None => Break(false),
                },
                None => missing_link(&current),
            })
        },
    )?;
    Ok(result.unwrap_or(false))
}
