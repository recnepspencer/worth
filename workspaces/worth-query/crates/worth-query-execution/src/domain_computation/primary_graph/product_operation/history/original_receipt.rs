//! Read the exact original receipt commit under a freshly admitted branch.
use super::*;
use std::sync::Arc;
use worth_query_execution_runtime::facade::ports::{
    ProductBranchInternalPort as _, ProductBranchLeaseInternalPort as _,
    ProductRuntimeInternalPort as _,
};
use worth_runtime_world::facade::{
    ProductBranchAncestorSelectionDenial, RuntimeWorldServiceDenial,
};

use crate::domain_computation::primary_graph::{
    WorthQueryApplicationReadObservation, WorthQueryRecoveredApplicationCommitReceipt,
};

/// Refusal to select the retained ancestry of a recovered receipt.
#[derive(Debug)]
pub enum WorthQueryOriginalReceiptSelectionDenial {
    Product(WorthQueryProductBranchAdmissionDenial),
    Ancestry(RuntimeWorldServiceDenial<ProductBranchAncestorSelectionDenial>),
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Pin the original publication through the selected receiver's retained
    /// first-parent history and World's recorded workspace adoption lineage.
    pub fn select_original_receipt_observation(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        branch: WorthQueryProductBranch,
        receipt: &WorthQueryRecoveredApplicationCommitReceipt,
        maximum: Option<NonZeroUsize>,
    ) -> Result<Arc<WorthQueryApplicationReadObservation>, WorthQueryOriginalReceiptSelectionDenial>
    {
        use WorthQueryOriginalReceiptSelectionDenial as Denial;
        let runtime = self.product_runtime();
        let execution = execution_request_for(phase, runtime).map_err(|_| {
            Denial::Product(WorthQueryProductBranchAdmissionDenial::Refused(
                AdmissionRefusal::ForeignPhase,
            ))
        })?;
        let receiver = runtime
            .admit_product_occurrence(branch.occurrence())
            .map_err(Denial::Product)?;
        let original = runtime
            .owner_ref()
            .observation_port()
            .observe_original_publication_ancestor(
                &execution,
                receiver.observation(),
                receipt.new_product_head(),
                maximum,
            )
            .map_err(Denial::Ancestry)?;
        let lease = runtime
            .lease_from_observation(original)
            .map_err(Denial::Product)?;
        self.on_product(&execution, lease)
            .map(WorthQuerySelectedProductOperation::retain_application_read)
            .map_err(Denial::Product)
    }
}
