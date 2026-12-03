use std::sync::Arc;

use crate::branch::reference::RelationalBranchReferenceCell;
use crate::branch::reference_checkpoint_data::RelationalBranchCellCheckpoint;
use crate::branch::root::{RelationalBranchRoot, RelationalRootCommitEvidence};
use crate::durability::data::branch_lifecycle_images::DurableBranchLifecycleImage;
use crate::history::data::CommitId;
use worth_foundational::FoundationalBranchTarget;

use super::history_recovery_denial::RelationalHistoryRecoveryDenial;
use super::history_recovery_lineage::RecoveredBranchLineage;
use super::history_recovery_validation::{
    validate_branch_target_artifact, validate_branch_target_envelope,
    validate_recovered_branch_cell,
};
use super::HistorySubsystem;
use crate::history::data::BranchId;

impl HistorySubsystem {
    /// Restore every branch a checkpoint holds with the lifecycle posture it
    /// recorded, and the retired names it recorded: an archive, a pending
    /// deletion or a retired name survives recovery (D8).
    pub fn restore_branch_cells<'a>(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        checkpoints: &[RelationalBranchCellCheckpoint],
        lifecycle: &[DurableBranchLifecycleImage],
        retired_names: &[crate::history::data::BranchId],
        retired_edges: impl Iterator<Item = (&'a BranchId, &'a BranchId)> + Clone,
        roots: &std::collections::BTreeMap<CommitId, Arc<RelationalBranchRoot>>,
        schema_registry: &crate::schema::data::RelationalSchemaRegistry,
    ) -> Result<(), RelationalHistoryRecoveryDenial> {
        if checkpoints.is_empty() {
            return Err("durable checkpoint omitted exact branch-cell state"
                .to_owned()
                .into());
        }
        let postures = recorded_postures(checkpoints, lifecycle)?;
        let mut cells = std::collections::BTreeMap::new();
        for checkpoint in checkpoints.iter().cloned() {
            let root = match checkpoint.observation.target() {
                FoundationalBranchTarget::Empty => Some(RelationalBranchRoot::empty_with_schema(
                    schema_registry,
                    crate::schema::data::runtime_descriptor_semantics_policy()
                        .current_write_version(),
                )),
                FoundationalBranchTarget::Basis(target) => {
                    let commit_id = CommitId(target.selected_commit_id());
                    validate_branch_target_artifact(
                        self,
                        &checkpoint.branch_id,
                        checkpoint.observation.target(),
                    )?;
                    let root = roots.get(&commit_id).ok_or_else(|| {
                        format!(
                            "durable branch cell references missing branch-root image or region directory `{}`",
                            commit_id.0
                        )
                    })?;
                    let linked = match root.commit_evidence() {
                        Some(RelationalRootCommitEvidence::Original(_)) => {
                            let envelope =
                                self.recorded_commit_envelope(commit_id).ok_or_else(|| {
                                    format!(
                                        "branch cell `{}` references missing commit artifact `{}`",
                                        checkpoint.branch_id.0, commit_id.0,
                                    )
                                })?;
                            validate_branch_target_envelope(
                                &envelope,
                                &checkpoint.branch_id,
                                checkpoint.observation.target(),
                            )?;
                            root.links_envelope(&envelope)
                        }
                        Some(RelationalRootCommitEvidence::Checkpoint(commit)) => self
                            .commit_artifact(commit_id)
                            .is_some_and(|artifact| commit.links_artifact(&artifact)),
                        None => false,
                    };
                    if root.descriptor() != Some(target.roots()) || !linked {
                        return Err(format!(
                            "durable branch-root directory does not match target `{}`",
                            commit_id.0
                        )
                        .into());
                    }
                    self.root_identity_issuer.observe_root(root);
                    Some(Arc::clone(root))
                }
            };
            let mut cell = RelationalBranchReferenceCell::from_checkpoint_with_root(
                self.runtime_instance_id,
                checkpoint,
                root,
            )
            .map_err(|denial| format!("invalid durable branch-cell state: {denial:?}"))?;
            cell.bind_basis_registry_metrics(Arc::clone(&self.basis_registry_metrics));
            let branch_id = cell.identity().branch_id().clone();
            if let Some(posture) = postures.get(&branch_id) {
                cell.restore_lifecycle_posture(*posture);
            }
            if cells.insert(branch_id.clone(), cell).is_some() {
                return Err(
                    format!("duplicate durable branch-cell state for `{}`", branch_id.0).into(),
                );
            }
        }
        if !cells.contains_key(&self.main_branch) {
            return Err("durable checkpoint omitted the configured main branch cell"
                .to_owned()
                .into());
        }
        self.recovered_branch_lineage =
            RecoveredBranchLineage::readmit(execution, &cells, retired_edges)
                .map_err(RelationalHistoryRecoveryDenial::Source)?;
        self.branch_cells.restore_all(cells);
        self.restore_retired_branch_names(retired_names)?;
        self.rebuild_checkpoint_catalog(checkpoints)?;
        self.try_reset_retention_owner(self.runtime_instance_id)
            .map_err(|denial| {
                format!(
                    "durable branch-head retention admission denied during recovery: {denial:?}"
                )
            })?;
        for cell in self.branch_cells.values() {
            validate_recovered_branch_cell(execution, self, &cell)?;
        }
        Ok(())
    }
}

/// The posture recorded for each branch cell: exactly one per cell, naming
/// no branch the checkpoint does not hold.
fn recorded_postures(
    checkpoints: &[RelationalBranchCellCheckpoint],
    lifecycle: &[DurableBranchLifecycleImage],
) -> Result<
    std::collections::BTreeMap<
        crate::history::data::BranchId,
        crate::branch::lifecycle::RelationalBranchLifecyclePosture,
    >,
    String,
> {
    let mut postures = std::collections::BTreeMap::new();
    for image in lifecycle {
        if postures
            .insert(image.branch_id.clone(), image.posture)
            .is_some()
        {
            return Err(format!(
                "durable checkpoint records two postures for branch `{}`",
                image.branch_id.0
            ));
        }
    }
    let cells = checkpoints
        .iter()
        .map(|checkpoint| &checkpoint.branch_id)
        .collect::<std::collections::BTreeSet<_>>();
    if postures.len() != cells.len() || postures.keys().any(|branch| !cells.contains(branch)) {
        return Err("durable checkpoint branch postures do not match its branch cells".to_owned());
    }
    Ok(postures)
}
