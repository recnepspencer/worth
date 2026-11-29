//! Shared runtime custody for an owned whole-result live subscription.
use std::any::Any;
use std::sync::{Arc, Mutex};

use super::WorthQuerySharedLiveRuntime;
use crate::domain_computation::primary_graph::application_installation::WorthQueryProgramApplicationRuntime;
use crate::domain_computation::primary_graph::application_runtime::{
    WorthQueryPrimaryGraphApplicationRuntime, WorthQueryPrimaryGraphApplicationRuntimeInner,
};
use crate::domain_computation::primary_graph::WorthQueryCommittedProductPublication;
use worth_query_declaration::facade::{
    application_program::ApplicationProgramDefinition, application_schema::ApplicationSchema,
};
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_lineage::facade::ports::CommittedProductPublicationInternalPort as _;
use worth_query_execution_runtime::facade::execution_runtime::product_world::WorthQueryProductRootIdentity;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;

trait SharedPrimaryRuntime<Schema>: WorthQuerySharedLiveRuntime<Schema> {
    fn application(&self) -> &WorthQueryPrimaryGraphApplicationRuntime<Schema>;
}

trait LiveAlias<Schema>: Send + Sync {
    fn retain(&self) -> Option<Arc<dyn SharedPrimaryRuntime<Schema>>>;
    fn park(&self) -> bool;
    fn restore(&self, original: &dyn Any);
}

/// Keeps the installed runtime of an owned live subscription in service.
pub struct WorthQueryLiveRuntimeKeepalive<Schema> {
    alias: Arc<dyn LiveAlias<Schema>>,
}

impl<Schema> Clone for WorthQueryLiveRuntimeKeepalive<Schema> {
    fn clone(&self) -> Self {
        Self {
            alias: self.alias.clone(),
        }
    }
}

impl<Schema> WorthQueryLiveRuntimeKeepalive<Schema> {
    /// Checks the exact runtime without extending its hold beyond this call.
    pub fn belongs_to(
        &self,
        application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    ) -> bool {
        self.alias
            .retain()
            .is_some_and(|runtime| std::ptr::eq(runtime.application(), application))
    }

    /// Lends the runtime to one lease operation.
    pub fn live_backing(&self) -> Option<Arc<dyn WorthQuerySharedLiveRuntime<Schema>>> {
        self.alias.retain().map(|runtime| runtime as _)
    }

    /// Parks only the runtime alias before Home close admission.
    #[doc(hidden)]
    pub fn park(&self) -> bool {
        self.alias.park()
    }

    /// Restores the exact original installed runtime after a close refusal.
    #[doc(hidden)]
    pub fn restore(&self, original: &dyn Any) {
        self.alias.restore(original);
    }

    /// Releases the observer's alias only while the original provider still owns it.
    #[doc(hidden)]
    pub fn park_publication(&self, publication: &mut WorthQueryCommittedProductPublication) -> bool {
        let Some(retained) = self.find_publication(publication) else {
            return false;
        };
        if let (Some(original), Some(provider)) =
            (publication.original_movement(), retained.original_movement())
            && std::ptr::eq(original, provider)
        {
            publication.settle_for_ready_cache();
            return true;
        }
        false
    }

    #[doc(hidden)]
    pub fn restore_publication(&self, publication: &mut WorthQueryCommittedProductPublication) {
        if let Some(retained) = self.find_publication(publication) {
            *publication = retained;
        }
    }

    fn find_publication(
        &self,
        publication: &WorthQueryCommittedProductPublication,
    ) -> Option<WorthQueryCommittedProductPublication> {
        let runtime = self.alias.retain()?;
        let retained = runtime
            .application()
            .inner()
            .runtime
            .primary_provider_ref()
            .observe_completed_application(publication.relational_commit())?;
        let actual = retained.committed_product_publication();
        (actual.composite_commit() == publication.composite_commit()).then(|| actual.clone())
    }
}

struct ProgramLiveAlias<Schema, Program> {
    runtime: Mutex<Option<Arc<WorthQueryProgramApplicationRuntime<Schema, Program>>>>,
    root: Arc<WorthQueryProductRootIdentity>,
}

impl<S, P> LiveAlias<S> for ProgramLiveAlias<S, P>
where
    S: ApplicationSchema + 'static,
    P: ApplicationProgramDefinition<S> + 'static,
{
    fn retain(&self) -> Option<Arc<dyn SharedPrimaryRuntime<S>>> {
        self.runtime
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
            .map(|runtime| runtime as _)
    }

    fn park(&self) -> bool {
        self.runtime
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .is_some()
    }

    fn restore(&self, original: &dyn Any) {
        if let Some(runtime) = original.downcast_ref::<WorthQueryProgramApplicationRuntime<S, P>>()
            && Arc::ptr_eq(&self.root, &root_identity(runtime))
        {
            self.runtime
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get_or_insert_with(|| Arc::new(runtime.clone()));
        }
    }
}

impl<S, P> SharedPrimaryRuntime<S> for WorthQueryProgramApplicationRuntime<S, P>
where
    S: ApplicationSchema,
    P: ApplicationProgramDefinition<S>,
{
    fn application(&self) -> &WorthQueryPrimaryGraphApplicationRuntime<S> {
        self.backing.runtime()
    }
}

impl<S, P> WorthQuerySharedLiveRuntime<S> for WorthQueryProgramApplicationRuntime<S, P>
where
    S: ApplicationSchema,
    P: ApplicationProgramDefinition<S>,
{
    fn live_runtime(&self) -> &WorthQueryPrimaryGraphApplicationRuntimeInner<S> {
        self.backing.runtime().inner()
    }
}

fn root_identity<S, P>(
    runtime: &WorthQueryProgramApplicationRuntime<S, P>,
) -> Arc<WorthQueryProductRootIdentity> {
    runtime
        .runtime()
        .inner()
        .runtime
        .product_runtime_ref()
        .root_identity()
}

impl<S, P> WorthQueryProgramApplicationRuntime<S, P>
where
    S: ApplicationSchema + 'static,
    P: ApplicationProgramDefinition<S> + 'static,
{
    /// Shared custody of this installed runtime for owned live subscriptions.
    pub fn live_keepalive(&self) -> WorthQueryLiveRuntimeKeepalive<S> {
        WorthQueryLiveRuntimeKeepalive {
            alias: Arc::new(ProgramLiveAlias {
                runtime: Mutex::new(Some(Arc::new(self.clone()))),
                root: root_identity(self),
            }),
        }
    }
}
