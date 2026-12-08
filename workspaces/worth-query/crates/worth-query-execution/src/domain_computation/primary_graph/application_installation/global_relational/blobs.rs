use super::GlobalQueryApplication;
use crate::domain_computation::primary_graph::{
    home_world_management::home_world_ports, WorthQueryPrimaryGraphApplicationRuntime,
};
use crate::facade::primary_graph::{
    WorthQueryApplicationCommitReceipt, WorthQueryRecoveredApplicationCommitReceipt,
};
use std::sync::atomic::Ordering;
use worth_query_declaration::facade::{
    application_schema::{ApplicationScalarValueBinding, ApplicationSchema},
    blobs::BlobFieldBinding,
};
use worth_runtime_world::facade::{BlobCollection, BlobSnapshotHold, BlobStageDenial};

impl<S> GlobalQueryApplication<S> {
    #[doc(hidden)]
    pub fn blob_snapshot_hold(&self) -> Option<BlobSnapshotHold> {
        self.blob_custody
            .load(Ordering::Acquire)
            .then(|| self.world.hold_blob_snapshot())
    }

    #[doc(hidden)]
    pub fn begin_blob_collection(&self) -> Result<Option<BlobCollection>, BlobStageDenial> {
        if !self.blob_custody.load(Ordering::Acquire) {
            return Ok(None);
        }
        self.world.begin_blob_collection()
    }
}

impl<S: ApplicationSchema> GlobalQueryApplication<S> {
    pub(super) fn bind_blob_reference_lifecycle(
        &self,
        application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    ) {
        if application.has_blob_fields() {
            assert!(home_world_ports(application)
                .branch_port()
                .install_blob_custody(self.world.clone()));
            self.blob_custody.store(true, Ordering::Release);
        }
    }
}

impl<S: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<S> {
    #[doc(hidden)]
    pub fn has_blob_fields(&self) -> bool {
        self.installed_schema()
            .value_bindings()
            .bindings()
            .any(|binding| binding.identity() == &BlobFieldBinding::IDENTITY)
    }

    #[doc(hidden)]
    pub fn remember_blob_receipt(&self, receipt: &WorthQueryApplicationCommitReceipt) {
        self.inner.primary_provider.remember_blob_receipt(receipt);
    }

    #[doc(hidden)]
    pub fn replay_blob_receipt(
        &self,
        recovered: &WorthQueryRecoveredApplicationCommitReceipt,
    ) -> Option<WorthQueryApplicationCommitReceipt> {
        self.inner.primary_provider.replay_blob_receipt(recovered)
    }
}
