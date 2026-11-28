use worth_signal::facade::adapters::BranchStateProofReport;
use worth_signal::facade::history::{RuntimeBranch, RuntimeSnapshot};

use crate::boundary::errors::WorthSignalJsError;
use crate::recipe::model::TransactionOp;
use crate::runtime::core::{
    WorkerApplyTransactionToBranchReceipt, WorkerApplyTransactionToBranchRequest,
    WorkerBranchBasisReceipt, WorkerCloseoutEffectBranchReceipt, WorkerCloseoutEffectBranchRequest,
    WorkerForkBranchReceipt, WorkerForkBranchRequest, WorkerRetireBranchReceipt,
    WorkerRetireBranchRequest, WorkerRetireBranchesReceipt, WorkerRetireBranchesRequest,
};
use crate::runtime::summaries::{ReplaySummary, RuntimeSnapshotEnvelope};

use super::{WorkerBranchTruthEnvelope, WorkerCommittedTransactionEnvelope, WorkerRuntimeShell};

impl WorkerRuntimeShell {
    pub fn worker_branch_basis(
        &self,
        branch_id: u64,
    ) -> Result<WorkerBranchBasisReceipt, WorthSignalJsError> {
        self.core.worker_branch_basis(branch_id)
    }

    pub fn fork_worker_branch(
        &mut self,
        request: WorkerForkBranchRequest,
    ) -> Result<WorkerForkBranchReceipt, WorthSignalJsError> {
        let receipt = self.core.fork_worker_branch(request)?;

        Ok(receipt)
    }

    pub fn apply_transaction_to_worker_branch(
        &mut self,
        request: WorkerApplyTransactionToBranchRequest,
    ) -> Result<WorkerApplyTransactionToBranchReceipt, WorthSignalJsError> {
        let receipt = self.core.apply_transaction_to_worker_branch(request)?;

        Ok(receipt)
    }

    pub fn retire_worker_branch(
        &mut self,
        request: WorkerRetireBranchRequest,
    ) -> Result<WorkerRetireBranchReceipt, WorthSignalJsError> {
        let receipt = self.core.retire_worker_branch(request)?;

        Ok(receipt)
    }

    pub fn retire_worker_branches(
        &mut self,
        request: WorkerRetireBranchesRequest,
    ) -> Result<WorkerRetireBranchesReceipt, WorthSignalJsError> {
        let receipt = self.core.retire_worker_branches(request)?;

        Ok(receipt)
    }

    pub fn closeout_worker_effect_branch(
        &mut self,
        request: WorkerCloseoutEffectBranchRequest,
    ) -> Result<WorkerCloseoutEffectBranchReceipt, WorthSignalJsError> {
        let receipt = self.core.closeout_worker_effect_branch(request)?;

        Ok(receipt)
    }

    pub fn apply_committed_transaction(
        &mut self,
        ops: Vec<TransactionOp>,
    ) -> Result<WorkerCommittedTransactionEnvelope, WorthSignalJsError> {
        let run_summary = self.core.apply_transaction(ops)?;
        let branch = self.core.current_branch();
        let committed_truth_digest = super::committed_truth_digest_for_runtime(&self.core)?;
        let envelope = WorkerCommittedTransactionEnvelope::from_committed_worker_transaction(
            branch.id.0,
            committed_truth_digest,
            run_summary,
        );

        Ok(envelope)
    }

    pub fn create_branch(&mut self, name: String) -> Result<RuntimeBranch, WorthSignalJsError> {
        let branch = self.core.create_branch(name)?;

        Ok(branch)
    }

    pub fn current_branch(&self) -> RuntimeBranch {
        self.core.current_branch()
    }

    pub fn branches(&self) -> Vec<RuntimeBranch> {
        self.core.branches()
    }

    pub fn switch_branch(
        &mut self,
        branch_id: u64,
    ) -> Result<WorkerBranchTruthEnvelope, WorthSignalJsError> {
        self.core.switch_branch(branch_id)?;

        self.branch_truth_envelope()
    }

    pub fn branch_snapshot(
        &mut self,
        branch_id: u64,
    ) -> Result<RuntimeSnapshot, WorthSignalJsError> {
        let snapshot = self.core.branch_snapshot(branch_id)?;

        Ok(snapshot)
    }

    pub fn replay_for_branch(
        &mut self,
        branch_id: u64,
    ) -> Result<ReplaySummary, WorthSignalJsError> {
        self.core.replay_for_branch(branch_id)
    }

    pub fn branch_snapshot_id(&mut self, branch_id: u64) -> Result<u64, WorthSignalJsError> {
        self.core.branch_snapshot_id(branch_id)
    }

    pub fn branch_snapshot_envelope(
        &mut self,
        branch_id: u64,
    ) -> Result<RuntimeSnapshotEnvelope, WorthSignalJsError> {
        self.core.branch_snapshot_envelope(branch_id)
    }

    pub fn branch_state_proof(
        &self,
        branch_id: u64,
    ) -> Result<BranchStateProofReport, WorthSignalJsError> {
        self.core.branch_state_proof(branch_id)
    }

    pub fn export_worker_snapshot_envelope(
        &mut self,
    ) -> Result<RuntimeSnapshotEnvelope, WorthSignalJsError> {
        let snapshot = self.core.snapshot()?;

        Ok(snapshot)
    }

    pub fn restore_snapshot(
        &mut self,
        snapshot: RuntimeSnapshotEnvelope,
    ) -> Result<WorkerBranchTruthEnvelope, WorthSignalJsError> {
        self.core.restore_snapshot(snapshot)?;

        self.branch_truth_envelope()
    }

    pub fn restore_branch_snapshot(
        &mut self,
        branch_id: u64,
        snapshot: RuntimeSnapshot,
    ) -> Result<WorkerBranchTruthEnvelope, WorthSignalJsError> {
        self.core.restore_branch_snapshot(branch_id, snapshot)?;

        self.branch_truth_envelope_for_branch(branch_id)
    }

    pub fn restore_branch_snapshot_by_id(
        &mut self,
        branch_id: u64,
        snapshot_id: u64,
    ) -> Result<WorkerBranchTruthEnvelope, WorthSignalJsError> {
        self.core
            .restore_branch_snapshot_by_id(branch_id, snapshot_id)?;

        self.branch_truth_envelope_for_branch(branch_id)
    }

    #[cfg(test)]
    pub fn read_value(
        &mut self,
        id: &str,
    ) -> Result<crate::expression::model::SignalValue, WorthSignalJsError> {
        self.core.read_value(id)
    }

    #[cfg(test)]
    pub fn peek_value(
        &self,
        id: &str,
    ) -> Result<crate::expression::model::SignalValue, WorthSignalJsError> {
        self.core.peek_value(id)
    }

    pub fn branch_truth_envelope(&self) -> Result<WorkerBranchTruthEnvelope, WorthSignalJsError> {
        let branch = self.core.current_branch();
        self.branch_truth_envelope_for_branch(branch.id.0)
    }

    pub(in crate::runtime::worker_host) fn branch_truth_envelope_for_branch(
        &self,
        branch_id: u64,
    ) -> Result<WorkerBranchTruthEnvelope, WorthSignalJsError> {
        let proof = self.core.branch_state_proof(branch_id)?;
        Ok(WorkerBranchTruthEnvelope::from_worker_branch(
            proof.branch_id,
            proof.branch_name,
            proof.snapshot_id,
            proof.state_digest,
        ))
    }
}
