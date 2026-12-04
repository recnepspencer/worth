//! Readonly contacts and warm current-fact readmission probes.
use super::*;
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
impl<S: ApplicationSchema + 'static> WorthQueryPrimaryGraphApplicationRuntime<S> {
    #[doc(hidden)]
    pub fn current_ownership_sources_for_record_for_test(
        &self,
        record: EntityId,
        request: &WorthQueryRequestScope,
    ) -> Result<Vec<EntityId>, WorthQueryAdvancementDenial> {
        self.with_application_advancement(request, |phase| {
            let execution = execution_request_for(&phase, &self.runtime.product_runtime)?;
            let (_, product, _) = self
                .on_branch(self.current_world())
                .select(&phase)
                .expect("actual Query product")
                .into_parts();
            let graph = self.runtime.primary_graph().expect("actual Query graph");
            Ok(graph
                .integration_handle()
                .with_runtime(&execution, |runtime| {
                    runtime.current_ownership_sources_for_record_for_test(
                        &execution,
                        product.relational_basis(),
                        record,
                    )
                })
                .expect("actual current custody count"))
        })?
    }
}

impl<S: ApplicationSchema + 'static> WorthQueryPrimaryGraphApplicationRuntime<S> {
    #[doc(hidden)]
    pub fn current_ownership_contacts_for_record_for_test(
        &self,
        record: EntityId,
        request: &WorthQueryRequestScope,
    ) -> Result<
        worth_relational::facade::runtime::CurrentOwnershipContactsForTest,
        WorthQueryAdvancementDenial,
    > {
        self.with_application_advancement(request, |phase| {
            let execution = execution_request_for(&phase, &self.runtime.product_runtime)?;
            let (_, product, _) = self
                .on_branch(self.current_world())
                .select(&phase)
                .expect("actual Query product")
                .into_parts();
            let graph = self.runtime.primary_graph().expect("actual Query graph");
            Ok(graph
                .integration_handle()
                .with_runtime(&execution, |runtime| {
                    runtime.current_ownership_contacts_for_record_for_test(
                        &execution,
                        product.relational_basis(),
                        record,
                    )
                })
                .expect("actual current custody count"))
        })?
    }
}

impl<S: ApplicationSchema + 'static> WorthQueryPrimaryGraphApplicationRuntime<S> {
    #[doc(hidden)]
    pub fn current_ownership_descendants_for_record_for_test(
        &self,
        source: EntityId,
        request: &WorthQueryRequestScope,
    ) -> Result<Vec<EntityId>, WorthQueryAdvancementDenial> {
        self.with_application_advancement(request, |phase| {
            let execution = execution_request_for(&phase, &self.runtime.product_runtime)?;
            let (_, product, _) = self
                .on_branch(self.current_world())
                .select(&phase)
                .expect("actual Query product")
                .into_parts();
            let graph = self.runtime.primary_graph().expect("actual Query graph");
            Ok(graph
                .integration_handle()
                .with_runtime(&execution, |runtime| {
                    runtime.current_ownership_descendants_for_record_for_test(
                        &execution,
                        product.relational_basis(),
                        source,
                    )
                })
                .expect("actual current cascade closure"))
        })?
    }
}

impl<S: ApplicationSchema + 'static> WorthQueryPrimaryGraphApplicationRuntime<S> {
    /// Observe the actual custody reader during a public Query operation.
    #[doc(hidden)]
    pub fn record_current_ownership_contacts_for_test(
        &self,
        request: &WorthQueryRequestScope,
        observer: impl Fn(worth_relational::facade::runtime::CurrentOwnershipContactsForTest) + 'static,
    ) -> Result<impl Sized, WorthQueryAdvancementDenial> {
        self.with_application_advancement(request, |phase| {
            let execution = execution_request_for(&phase, &self.runtime.product_runtime)?;
            let graph = self.runtime.primary_graph().expect("actual Query graph");
            Ok(graph
                .integration_handle()
                .with_runtime(&execution, |runtime| {
                    runtime.record_current_ownership_contacts_for_test(observer)
                }))
        })?
    }
}
