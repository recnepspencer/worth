use serde::Serialize;
use worth_signal::facade::history::RuntimeSnapshot;

use crate::boundary::errors::WorthSignalJsError;

use super::{canonical_certification_digest, WorkerBranchTruthEnvelope, WorkerRuntimeShell};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerReplayRestoreCapabilityReport {
    pub envelope_family: &'static str,
    pub restore_outcome: &'static str,
    pub exact_restore_artifact: &'static str,
    pub incompatibility_artifact: &'static str,
    pub branch_id: u64,
    pub snapshot_id: u64,
    pub replay_frame_count: u64,
    pub worker_first_truth_digest: String,
    pub snapshot_digest: String,
    pub replay_restore_digest: String,
    pub capability_availability_digest: String,
    pub replay_import_compatibility_digest: String,
    pub placement_identity_digest: String,
    pub lowered_plan_identity_digest: String,
    pub branch_restore_digest: String,
    pub fallback_count: u64,
    pub restored_branch: WorkerBranchTruthEnvelope,
}

impl WorkerReplayRestoreCapabilityReport {
    pub(in crate::runtime::worker_host) fn same_runtime_exact_restore(
        shell: &mut WorkerRuntimeShell,
        branch_id: u64,
        snapshot: RuntimeSnapshot,
    ) -> Result<Self, WorthSignalJsError> {
        let snapshot_id = snapshot.meta.snapshot_id.0;
        let snapshot_digest = canonical_certification_digest(&snapshot)?;
        let replay_before_restore = shell.core.replay_for_branch(branch_id)?;
        let replay_before_restore_digest = canonical_certification_digest(&replay_before_restore)?;

        shell.core.restore_branch_snapshot(branch_id, snapshot)?;

        let restored_branch = shell.branch_truth_envelope_for_branch(branch_id)?;
        let replay_after_restore = shell.core.replay_for_branch(branch_id)?;
        let replay_after_restore_digest = canonical_certification_digest(&replay_after_restore)?;
        let placement = shell.core.worker_callback_placement_eligibility()?;
        let replay_frame_count = replay_after_restore.frames.len() as u64;
        let lowered_plan_identity_digest = historical_lowered_plan_identity_digest(
            placement.placement_identity_digest.as_str(),
            placement.replay_import_compatibility_digest.as_str(),
        )?;
        let replay_restore_digest = canonical_certification_digest(&(
            "workerReplayRestoreCapability",
            "SameRuntimeExactRestore",
            snapshot_digest.as_str(),
            replay_before_restore_digest.as_str(),
            replay_after_restore_digest.as_str(),
            restored_branch.committed_truth_digest.as_str(),
            placement.placement_identity_digest.as_str(),
            placement.replay_import_compatibility_digest.as_str(),
            lowered_plan_identity_digest.as_str(),
            placement.capability_availability_digest.as_str(),
        ))?;
        let branch_restore_digest = canonical_certification_digest(&(
            "workerBranchRestoreCapability",
            branch_id,
            snapshot_id,
            restored_branch.committed_truth_digest.as_str(),
            replay_restore_digest.as_str(),
        ))?;

        Ok(Self {
            envelope_family: "replayRestoreCapability",
            restore_outcome: "SameRuntimeExactRestore",
            exact_restore_artifact: "sameRuntimeBranchSnapshotStore",
            incompatibility_artifact: "none",
            branch_id,
            snapshot_id,
            replay_frame_count,
            worker_first_truth_digest: restored_branch.committed_truth_digest.clone(),
            snapshot_digest,
            replay_restore_digest,
            capability_availability_digest: placement.capability_availability_digest,
            replay_import_compatibility_digest: placement.replay_import_compatibility_digest,
            placement_identity_digest: placement.placement_identity_digest,
            lowered_plan_identity_digest,
            branch_restore_digest,
            fallback_count: 0,
            restored_branch,
        })
    }
}

pub(in crate::runtime::worker_host) fn historical_lowered_plan_identity_digest(
    placement_identity_digest: &str,
    replay_import_compatibility_digest: &str,
) -> Result<String, WorthSignalJsError> {
    canonical_certification_digest(&(
        "workerHistoricalLoweredPlanIdentity",
        placement_identity_digest,
        replay_import_compatibility_digest,
    ))
}

impl WorkerRuntimeShell {
    pub fn restore_branch_snapshot_with_capability_report(
        &mut self,
        branch_id: u64,
        snapshot: RuntimeSnapshot,
    ) -> Result<WorkerReplayRestoreCapabilityReport, WorthSignalJsError> {
        let report = WorkerReplayRestoreCapabilityReport::same_runtime_exact_restore(
            self, branch_id, snapshot,
        )?;

        Ok(report)
    }
}
