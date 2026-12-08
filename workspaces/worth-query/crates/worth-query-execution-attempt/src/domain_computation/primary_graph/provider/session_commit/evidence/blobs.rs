//! Retain issued blob receipts alongside their exact completed owner evidence.
use super::WorthQueryCompletedCommitEvidenceStore;
use crate::domain_computation::primary_graph::provider::idempotency::WorthQueryRecoveredApplicationCommitReceipt;
use crate::domain_computation::primary_graph::WorthQueryApplicationCommitReceipt;
use worth_query_execution_lineage::facade::ports::CommitReceiptInternalPort as _;

impl WorthQueryCompletedCommitEvidenceStore {
    pub(in super::super::super) fn remember_blob_receipt(
        &mut self,
        receipt: &WorthQueryApplicationCommitReceipt,
    ) {
        let commit = receipt.commit_reference();
        if self
            .performed_by_world
            .get(receipt.committed_product_publication().composite_commit())
            == Some(&commit.commit_id)
        {
            self.blob_receipts
                .entry(commit.commit_id)
                .or_insert_with(|| {
                    let mut retained = receipt.clone();
                    retained.settle_for_ready_cache();
                    retained
                });
        }
    }

    pub(in super::super::super) fn replay_blob_receipt(
        &self,
        recovered: &WorthQueryRecoveredApplicationCommitReceipt,
    ) -> Option<WorthQueryApplicationCommitReceipt> {
        let commit = recovered.commit_reference();
        self.blob_receipts
            .get(&commit.commit_id)
            .filter(|receipt| {
                receipt.commit_reference() == commit
                    && receipt.idempotency_binding().key_identity()
                        == recovered.idempotency_key_identity()
                    && receipt.attached_blobs() == recovered.attached_blobs()
            })
            .cloned()
    }
}
