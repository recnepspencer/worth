use super::idempotency::WorthQueryRecoveredApplicationCommitReceipt;
use super::WorthQueryPrimaryGraphProvider;
use crate::domain_computation::primary_graph::WorthQueryApplicationCommitReceipt;
use std::sync::{Arc, Weak};
use worth_runtime_world::facade::{BlobRef, GlobalRelationalWorld};

impl WorthQueryPrimaryGraphProvider {
    #[doc(hidden)]
    pub fn bind_blob_custody(&self, world: Weak<GlobalRelationalWorld>) {
        assert!(self.blob_custody.set(world).is_ok());
    }

    pub(super) fn readmit_blob_receipt(
        &self,
        ordinal: u64,
        receipt: &[u8],
    ) -> Option<Arc<[BlobRef]>> {
        self.blob_custody
            .get()?
            .upgrade()?
            .blob_staging()
            .readmit_published_receipt(ordinal, receipt)
            .ok()
    }

    pub(super) fn published_blob_refs(&self, ordinal: u64) -> Arc<[BlobRef]> {
        self.blob_custody
            .get()
            .and_then(Weak::upgrade)
            .map_or_else(Arc::default, |world| {
                world.blob_staging().published_references(ordinal)
            })
    }

    #[doc(hidden)]
    pub fn remember_blob_receipt(&self, receipt: &WorthQueryApplicationCommitReceipt) {
        if !receipt.attached_blobs().is_empty() {
            self.completed_commit_evidence
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remember_blob_receipt(receipt);
        }
    }

    #[doc(hidden)]
    pub fn replay_blob_receipt(
        &self,
        recovered: &WorthQueryRecoveredApplicationCommitReceipt,
    ) -> Option<WorthQueryApplicationCommitReceipt> {
        if recovered.attached_blobs().is_empty() {
            return None;
        }
        self.completed_commit_evidence
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .replay_blob_receipt(recovered)
    }
}
