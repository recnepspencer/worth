//! Shared runtime custody for an owned whole-result live subscription.
use std::sync::Arc;

use super::WorthQuerySharedLiveRuntime;
use crate::domain_computation::primary_graph::application_installation::WorthQueryProgramApplicationRuntime;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::primary_graph::WorthQueryCommittedProductPublication;
use worth_query_declaration::facade::{
    application_program::ApplicationProgramDefinition, application_schema::ApplicationSchema,
};
use worth_query_execution_lineage::facade::ports::CommittedProductPublicationInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;

type RuntimeAccess<Schema> =
    dyn Fn() -> Option<Arc<dyn WorthQuerySharedLiveRuntime<Schema>>> + Send + Sync;

/// Lends the serving runtime for one owned subscription call.
pub struct WorthQueryLiveRuntimeKeepalive<Schema> {
    access: Arc<RuntimeAccess<Schema>>,
}

impl<Schema> Clone for WorthQueryLiveRuntimeKeepalive<Schema> {
    fn clone(&self) -> Self {
        Self {
            access: self.access.clone(),
        }
    }
}

impl<Schema> WorthQueryLiveRuntimeKeepalive<Schema> {
    fn new(
        access: impl Fn() -> Option<Arc<dyn WorthQuerySharedLiveRuntime<Schema>>>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        Self {
            access: Arc::new(access),
        }
    }

    /// Checks the exact runtime without extending its hold beyond this call.
    pub fn belongs_to(
        &self,
        application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    ) -> bool {
        (self.access)()
            .is_some_and(|runtime| std::ptr::eq(runtime.live_runtime(), application.inner()))
    }

    /// Lends the runtime to one lease operation.
    pub fn live_backing(&self) -> Option<Arc<dyn WorthQuerySharedLiveRuntime<Schema>>> {
        (self.access)()
    }

    /// Releases the observer's alias only while the original provider still owns it.
    #[doc(hidden)]
    pub fn suspend_publication(
        &self,
        publication: &mut WorthQueryCommittedProductPublication,
    ) -> bool {
        let Some(retained) = self.find_publication(publication) else {
            return false;
        };
        if let (Some(original), Some(provider)) = (
            publication.original_movement(),
            retained.original_movement(),
        ) && std::ptr::eq(original, provider)
        {
            publication.settle_for_ready_cache();
            return true;
        }
        false
    }

    #[doc(hidden)]
    pub fn resume_publication(
        &self,
        publication: &mut WorthQueryCommittedProductPublication,
    ) -> bool {
        let Some(retained) = self.find_publication(publication) else {
            return false;
        };
        *publication = retained;
        true
    }

    fn find_publication(
        &self,
        publication: &WorthQueryCommittedProductPublication,
    ) -> Option<WorthQueryCommittedProductPublication> {
        let runtime = (self.access)()?;
        let retained = runtime
            .live_runtime()
            .runtime
            .primary_provider_ref()
            .observe_completed_application(publication.relational_commit())?;
        let actual = retained.committed_product_publication();
        (actual.composite_commit() == publication.composite_commit()).then(|| actual.clone())
    }
}

impl<S, P> WorthQueryProgramApplicationRuntime<S, P>
where
    S: ApplicationSchema + 'static,
    P: ApplicationProgramDefinition<S> + 'static,
{
    /// The runtime to lend when its exact installed backing is still serving.
    pub fn weak_runtime_access(&self) -> WorthQueryLiveRuntimeKeepalive<S> {
        let backing = Arc::downgrade(&self.backing);
        WorthQueryLiveRuntimeKeepalive::new(move || backing.upgrade().map(|backing| backing as _))
    }
    /// Scope owned live reads to the serving installed runtime.
    pub fn live_runtime_access(
        &self,
        access: impl Fn() -> Option<Self> + Send + Sync + 'static,
    ) -> WorthQueryLiveRuntimeKeepalive<S> {
        WorthQueryLiveRuntimeKeepalive::new(move || access().map(|runtime| runtime.backing as _))
    }
}
