use crate::history::{CompositeHistoryCatalogDenial, CompositeHistoryTraversal};
use crate::identity::CompositeCommitIdentity;
use crate::inspection::RuntimeWorldInspectionService;
use crate::lifecycle::{RuntimeWorldOwnerUnavailable, RuntimeWorldServiceDenial};
use std::num::NonZeroUsize;
use std::sync::{Arc, Weak};
/// Weak access to bounded, read-only World inspection.
///
/// ```compile_fail,E0599
/// use worth_runtime_world::facade::{CompositeCommitIdentity, RuntimeWorldInspectionPort};
///
/// fn protect(port: &RuntimeWorldInspectionPort, identity: &CompositeCommitIdentity) {
///     port.protect_performed_publication(identity);
/// }
/// ```
#[derive(Clone)]
pub struct RuntimeWorldInspectionPort {
    owner: Weak<dyn RuntimeWorldInspectionService + Send + Sync>,
}
impl RuntimeWorldInspectionPort {
    pub(in crate::lifecycle) fn new(
        owner: Weak<dyn RuntimeWorldInspectionService + Send + Sync>,
    ) -> Self {
        Self { owner }
    }
    fn service(
        &self,
    ) -> Result<Arc<dyn RuntimeWorldInspectionService + Send + Sync>, RuntimeWorldOwnerUnavailable>
    {
        let service = self
            .owner
            .upgrade()
            .ok_or_else(RuntimeWorldOwnerUnavailable::new)?;
        if !service.is_available() || !service.is_bootstrapped() {
            return Err(RuntimeWorldOwnerUnavailable::new());
        }
        Ok(service)
    }
    pub fn observe_program_activation_history(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        crate::durability::WorldProgramActivationHistory,
        RuntimeWorldServiceDenial<crate::durability::WorldReadmissionDenial>,
    > {
        self.service()?
            .observe_program_activation_history(request)
            .map_err(RuntimeWorldServiceDenial::Denied)
    }
    pub fn history_snapshot(
        &self,
    ) -> Result<crate::inspection::RuntimeWorldHistorySnapshot, RuntimeWorldOwnerUnavailable> {
        Ok(self.service()?.history_snapshot())
    }
    /// Cumulative registry work; concurrent attempts may contribute.
    pub fn trace_ancestry(
        &self,
        start: CompositeCommitIdentity,
        maximum: NonZeroUsize,
    ) -> Result<CompositeHistoryTraversal, RuntimeWorldServiceDenial<CompositeHistoryCatalogDenial>>
    {
        self.service()?
            .trace_ancestry(start, maximum)
            .map_err(RuntimeWorldServiceDenial::Denied)
    }

    pub fn performed_publication_page(
        &self,
        after: Option<&crate::history::RuntimeWorldPublicationCursor>,
        maximum: NonZeroUsize,
    ) -> Result<
        crate::history::RuntimeWorldPublicationPage,
        RuntimeWorldServiceDenial<CompositeHistoryCatalogDenial>,
    > {
        self.service()?
            .performed_publication_page(None, after, maximum)
            .map_err(RuntimeWorldServiceDenial::Denied)
    }

    /// Inspect the canonical publication frontier under the original request.
    pub fn performed_publication_page_with_request(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        after: Option<&crate::history::RuntimeWorldPublicationCursor>,
        maximum: NonZeroUsize,
    ) -> Result<
        crate::history::RuntimeWorldFundedPublicationPage,
        RuntimeWorldServiceDenial<CompositeHistoryCatalogDenial>,
    > {
        self.service()?
            .performed_publication_page(Some(request), after, maximum)
            .map(crate::history::RuntimeWorldFundedPublicationPage::from_page)
            .map_err(RuntimeWorldServiceDenial::Denied)
    }

    pub fn inspect_retention_with_request(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        key: &crate::inspection::RuntimeWorldRetentionKey,
    ) -> Result<
        Option<crate::inspection::RuntimeWorldRetentionEntry>,
        RuntimeWorldServiceDenial<crate::inspection::RuntimeWorldRetentionInspectionDenial>,
    > {
        use crate::inspection::RuntimeWorldRetentionInspectionDenial as Denial;
        request
            .consult()
            .map_err(|cause| RuntimeWorldServiceDenial::Denied(Denial::Request(cause)))?;
        self.inspect_retention(key)
    }

    pub fn inspect_retention(
        &self,
        key: &crate::inspection::RuntimeWorldRetentionKey,
    ) -> Result<
        Option<crate::inspection::RuntimeWorldRetentionEntry>,
        RuntimeWorldServiceDenial<crate::inspection::RuntimeWorldRetentionInspectionDenial>,
    > {
        self.service()?
            .inspect_retention(key)
            .map_err(RuntimeWorldServiceDenial::Denied)
    }

    pub fn recovery_page(
        &self,
        after: Option<&crate::inspection::RuntimeWorldRecoveryCursor>,
        maximum: NonZeroUsize,
    ) -> Result<
        crate::inspection::RuntimeWorldRecoveryPage,
        RuntimeWorldServiceDenial<crate::recovery::RuntimeWorldRecoveryDenial>,
    > {
        self.service()?
            .recovery_page(after, maximum)
            .map_err(RuntimeWorldServiceDenial::Denied)
    }

    pub fn recovery_snapshot(
        &self,
    ) -> Result<crate::inspection::RuntimeWorldRecoverySnapshot, RuntimeWorldOwnerUnavailable> {
        Ok(self.service()?.recovery_snapshot())
    }
    pub fn retention_snapshot(
        &self,
    ) -> Result<crate::inspection::RuntimeWorldRetentionSnapshot, RuntimeWorldOwnerUnavailable>
    {
        Ok(self.service()?.retention_snapshot())
    }
}
