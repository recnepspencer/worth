use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use crate::branch::reference::RelationalBranchReferenceCell;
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

#[path = "history_recovery_lineage/fork_walk_step.rs"]
mod fork_walk_step;
use fork_walk_step::ForkWalkStep;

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
    if artifact.identity().authoring_branch() == branch_id
        || history
            .recovered_branch_lineage
            .selected(branch_id, commit_id)
    {
        return Ok(());
    }
    if let Some(source) = fork_source_branch_id
        && let Some(fork) = fork_provenance.and_then(|provenance| provenance.target().as_basis())
        && history.recovered_lineage_contains_commit(
            execution,
            source,
            artifact.identity().authoring_branch(),
            commit_id,
        )?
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
    execution: &ExecutionRequest<'_, '_>,
    history: &HistorySubsystem,
    source_branch_id: &BranchId,
    target: &FoundationalBranchTarget<crate::branch::target::RelationalBranchTarget>,
) -> Result<(), RelationalRecoveryStop> {
    let FoundationalBranchTarget::Basis(target) = target else {
        return Ok(());
    };
    let commit_id = CommitId(target.selected_commit_id());
    let artifact = history.commit_artifact(commit_id).ok_or_else(|| {
        DurabilityError::corrupt_checkpoint(format!(
            "branch cell `{}` references missing commit artifact `{}`",
            source_branch_id.0, commit_id.0
        ))
    })?;
    if history.recovered_lineage_contains_commit(
        execution,
        source_branch_id,
        artifact.identity().authoring_branch(),
        commit_id,
    )? {
        return Ok(());
    }
    Err(DurabilityError::corrupt_checkpoint(format!(
        "fork provenance for `{}` selects foreign branch stream `{}`",
        source_branch_id.0,
        artifact.identity().authoring_branch().0
    ))
    .into())
}

/// The checkpoint's exact fork graph, shared by detached recovery observers.
/// Tail-only branches are read from their live owner cells.
#[derive(Debug, Default, Clone)]
pub(super) struct RecoveredBranchLineage {
    parents: Arc<HashMap<BranchId, Option<BranchId>>>,
    selections: Arc<BTreeMap<BranchId, BTreeSet<CommitId>>>,
}

impl RecoveredBranchLineage {
    pub(super) fn readmit<'a>(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        cells: &BTreeMap<BranchId, RelationalBranchReferenceCell>,
        retired_edges: impl Iterator<Item = (&'a BranchId, &'a BranchId)> + Clone,
    ) -> Result<(), RelationalRecoveryStop> {
        let mut parents = HashMap::new();
        for (branch, cell) in cells {
            account_work(execution, 1)?;
            parents.insert(branch.clone(), cell.fork_source_branch_id());
        }
        for (branch, parent) in retired_edges.clone() {
            account_work(execution, 1)?;
            if parents
                .insert(branch.clone(), Some(parent.clone()))
                .is_some()
            {
                return Err(DurabilityError::corrupt_checkpoint(
                    "checkpoint fork edge duplicates a branch",
                )
                .into());
            }
        }
        for (_, parent) in retired_edges {
            account_work(execution, 1)?;
            if !parents.contains_key(parent) {
                return Err(DurabilityError::corrupt_checkpoint(
                    "checkpoint retired fork parent is unavailable",
                )
                .into());
            }
        }
        self.parents = Arc::new(parents);
        Ok(())
    }
}

impl RecoveredBranchLineage {
    fn selected(&self, branch: &BranchId, commit: CommitId) -> bool {
        self.selections
            .get(branch)
            .is_some_and(|commits| commits.contains(&commit))
    }
}

impl HistorySubsystem {
    /// Carry an exact Native selection already validated by Complete chronology
    /// or applied by Native transition replay. Fork membership alone never
    /// authorizes selecting a descendant's authored commit.
    pub fn record_readmitted_navigation(&mut self, branch: &BranchId, commit: CommitId) {
        Arc::make_mut(&mut self.recovered_branch_lineage.selections)
            .entry(branch.clone())
            .or_default()
            .insert(commit);
    }

    /// Whether recovery admitted this branch's selection of this exact commit.
    pub fn was_readmitted_navigation_target(&self, branch: &BranchId, commit: CommitId) -> bool {
        self.recovered_branch_lineage.selected(branch, commit)
    }

    fn recovered_lineage_parent(&self, branch: &BranchId) -> Option<Option<BranchId>> {
        self.recovered_branch_lineage
            .parents
            .get(branch)
            .cloned()
            .or_else(|| {
                self.branch_cell(branch)
                    .map(|cell| cell.fork_source_branch_id())
            })
    }

    /// Follow only known checkpoint edges and live tail cells. Charge each
    /// examined node, including the terminal node. The graph size caps work
    /// even if a malformed chain is cyclic.
    pub fn recovered_lineage_contains(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        branch: &BranchId,
        candidate: &BranchId,
    ) -> Result<bool, RelationalRecoveryStop> {
        self.walk_recovered_lineage(execution, branch, |current| current == candidate)
    }

    fn recovered_lineage_contains_commit(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        branch: &BranchId,
        author: &BranchId,
        commit: CommitId,
    ) -> Result<bool, RelationalRecoveryStop> {
        self.walk_recovered_lineage(execution, branch, |current| {
            current == author || self.recovered_branch_lineage.selected(current, commit)
        })
    }

    fn walk_recovered_lineage(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        branch: &BranchId,
        found: impl Fn(&BranchId) -> bool,
    ) -> Result<bool, RelationalRecoveryStop> {
        let mut current = branch.clone();
        let fuel = self
            .recovered_branch_lineage
            .parents
            .len()
            .saturating_add(self.branch_cells.len());
        for _ in 0..fuel {
            account_work(execution, 1)?;
            match fork_walk_step::step(self.recovered_lineage_parent(&current), found(&current)) {
                ForkWalkStep::Stop(found) => return Ok(found),
                ForkWalkStep::Parent(parent) => current = parent,
            }
        }
        Ok(false)
    }
}

impl HistorySubsystem {
    /// Compare exact commits by first-parent receipts without loading their roots.
    pub fn is_first_parent_ancestor(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        ancestor: CommitId,
        descendant: CommitId,
    ) -> Result<bool, RelationalRecoveryStop> {
        inherits_fork_commit(execution, self, descendant, ancestor)
    }
}
