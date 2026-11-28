use serde::Serialize;
use worth_signal::facade::history::RuntimeSnapshot;

use crate::boundary::errors::WorthSignalJsError;
use crate::runtime::summaries::ReplayFrameSummary;

use super::{canonical_certification_digest, worker_replay_restore_capability, WorkerRuntimeShell};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerReplayCheckpointRetainedHistoryReport {
    pub envelope_family: &'static str,
    pub checkpoint_artifact: &'static str,
    pub retained_history_artifact: &'static str,
    pub exact_restore_artifact: &'static str,
    pub incompatibility_artifact: &'static str,
    pub branch_id: u64,
    pub snapshot_id: u64,
    pub checkpoint_replay_cursor: u64,
    pub full_replay_frame_count: u64,
    pub retained_replay_frame_count: u64,
    pub worker_first_truth_digest: String,
    pub checkpoint_digest: String,
    pub full_replay_digest: String,
    pub retained_history_digest: String,
    pub replay_restore_digest: String,
    pub capability_availability_digest: String,
    pub replay_import_compatibility_digest: String,
    pub placement_identity_digest: String,
    pub lowered_plan_identity_digest: String,
    pub fallback_count: u64,
}

impl WorkerReplayCheckpointRetainedHistoryReport {
    pub(in crate::runtime::worker_host) fn from_checkpoint(
        shell: &mut WorkerRuntimeShell,
        branch_id: u64,
        checkpoint: RuntimeSnapshot,
    ) -> Result<Self, WorthSignalJsError> {
        if checkpoint.meta.branch_id.0 != branch_id {
            return Err(WorthSignalJsError::invalid_input(
                "worker replay checkpoint certification requires a checkpoint from the certified branch",
            ));
        }
        let checkpoint_replay_cursor = checkpoint
            .meta
            .replay_head
            .map(|cursor| cursor.0)
            .ok_or_else(|| {
                WorthSignalJsError::invalid_input(
                    "worker replay checkpoint certification requires checkpoint replay cursor",
                )
            })?;
        let checkpoint_digest = canonical_certification_digest(&checkpoint)?;
        let checkpoint_snapshot_id = checkpoint.meta.snapshot_id.0;
        let full_replay = shell.core.replay_for_branch(branch_id)?;
        let retained_replay_frames: Vec<ReplayFrameSummary> = full_replay
            .frames
            .iter()
            .filter(|frame| {
                frame.cursor > checkpoint_replay_cursor
                    && frame.snapshot_id != Some(checkpoint_snapshot_id)
            })
            .cloned()
            .collect();
        if retained_replay_frames.is_empty() {
            return Err(WorthSignalJsError::invalid_input(
                "worker replay checkpoint certification requires retained history after checkpoint",
            ));
        }
        let full_replay_digest = canonical_certification_digest(&full_replay)?;
        let retained_history_digest = canonical_certification_digest(&(
            "workerCheckpointPlusRetainedHistory",
            branch_id,
            checkpoint_snapshot_id,
            checkpoint_replay_cursor,
            checkpoint_digest.as_str(),
            &retained_replay_frames,
        ))?;
        let current_branch = shell.branch_truth_envelope_for_branch(branch_id)?;
        let placement = shell.core.worker_callback_placement_eligibility()?;
        let lowered_plan_identity_digest =
            worker_replay_restore_capability::historical_lowered_plan_identity_digest(
                placement.placement_identity_digest.as_str(),
                placement.replay_import_compatibility_digest.as_str(),
            )?;
        let replay_restore_digest = canonical_certification_digest(&(
            "workerReplayCheckpointRetainedHistory",
            "workerBranchCheckpointSnapshot",
            "checkpointPlusRetainedReplayHistory",
            "checkpointPlusRetainedReplayHistory",
            "none",
            checkpoint_digest.as_str(),
            full_replay_digest.as_str(),
            retained_history_digest.as_str(),
            current_branch.committed_truth_digest.as_str(),
            placement.capability_availability_digest.as_str(),
            placement.replay_import_compatibility_digest.as_str(),
            placement.placement_identity_digest.as_str(),
            lowered_plan_identity_digest.as_str(),
        ))?;

        Ok(Self {
            envelope_family: "replayCheckpointRetainedHistory",
            checkpoint_artifact: "workerBranchCheckpointSnapshot",
            retained_history_artifact: "checkpointPlusRetainedReplayHistory",
            exact_restore_artifact: "checkpointPlusRetainedReplayHistory",
            incompatibility_artifact: "none",
            branch_id,
            snapshot_id: checkpoint_snapshot_id,
            checkpoint_replay_cursor,
            full_replay_frame_count: full_replay.frames.len() as u64,
            retained_replay_frame_count: retained_replay_frames.len() as u64,
            worker_first_truth_digest: current_branch.committed_truth_digest,
            checkpoint_digest,
            full_replay_digest,
            retained_history_digest,
            replay_restore_digest,
            capability_availability_digest: placement.capability_availability_digest,
            replay_import_compatibility_digest: placement.replay_import_compatibility_digest,
            placement_identity_digest: placement.placement_identity_digest,
            lowered_plan_identity_digest,
            fallback_count: 0,
        })
    }
}

impl WorkerRuntimeShell {
    pub fn record_worker_replay_checkpoint_retained_history(
        &mut self,
        branch_id: u64,
        checkpoint: RuntimeSnapshot,
    ) -> Result<WorkerReplayCheckpointRetainedHistoryReport, WorthSignalJsError> {
        let report = WorkerReplayCheckpointRetainedHistoryReport::from_checkpoint(
            self, branch_id, checkpoint,
        )?;

        Ok(report)
    }
}
