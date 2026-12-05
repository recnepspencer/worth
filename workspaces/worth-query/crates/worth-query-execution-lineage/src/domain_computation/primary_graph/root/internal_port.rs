//! Crate-boundary internal port for `WorthQueryPrimaryGraph` construction,
//! layout/application-publication access, runtime borrowing, integration handle
//! creation, and home retirement. Never exported on `worth-query-execution::facade`
//! or Host.

use std::sync::Arc;

use worth_query_installation::facade::ApplicationSchemaBindingIdentity;
use worth_relational::facade::runtime::RelationalRuntime;

use super::super::ordinary_read::WorthQueryReadingTable;
use super::super::schema_layout::WorthQueryPrimaryGraphLayout;
use super::application_publication::{ApplicationPublication, ApplicationPublicationSlot};
use super::home_retirement::PrimaryGraphSourceCustody;
use super::{WorthQueryPrimaryGraph, WorthQueryPrimaryGraphIntegrationHandle};
use crate::domain_computation::execution_runtime::{
    WorthQueryInvalidationResources, WorthQueryRuntimeAuthorityIdentity,
};
use crate::domain_computation::primary_graph::{
    WorthQueryHomeRetirementDenial, WorthQueryOperationHomeRetirementProgress,
};
use crate::ports::{ManagedDerivedViewPort, WorkflowRetentionPort};

pub trait PrimaryGraphInternalPort: Sized {
    fn from_installed_native(
        runtime_authority: WorthQueryRuntimeAuthorityIdentity,
        binding_identity: ApplicationSchemaBindingIdentity,
        layout: Arc<WorthQueryPrimaryGraphLayout>,
        runtime: RelationalRuntime,
        invalidation_resources: WorthQueryInvalidationResources,
        managed_views: Arc<dyn ManagedDerivedViewPort>,
    ) -> Self;

    fn from_installed_source(
        runtime_authority: WorthQueryRuntimeAuthorityIdentity,
        binding_identity: ApplicationSchemaBindingIdentity,
        layout: Arc<WorthQueryPrimaryGraphLayout>,
        source_owner: PrimaryGraphSourceCustody,
    ) -> Self;

    fn with_workflow_retention(self, workflow_retention: Arc<dyn WorkflowRetentionPort>) -> Self;
    fn bind_truth_partition(&mut self, role: worth_foundational::facade::TruthPartitionRole);
    fn install_readings(&mut self, readings: Option<WorthQueryReadingTable>);
    fn runtime_authority(&self) -> WorthQueryRuntimeAuthorityIdentity;
    fn relational_runtime_instance_id(&self) -> u64;
    fn layout(&self) -> &WorthQueryPrimaryGraphLayout;
    fn retain_layout(&self) -> Arc<WorthQueryPrimaryGraphLayout>;
    fn layout_ref(&self) -> &Arc<WorthQueryPrimaryGraphLayout>;
    fn application_publication_ref(&self) -> Option<&Arc<ApplicationPublication>>;
    fn take_installation_application_publication(&mut self) -> Option<Arc<ApplicationPublication>>;
    fn set_application_publication(&mut self, publication: Option<Arc<ApplicationPublication>>);
    fn managed_derived_views(&self) -> Arc<dyn ManagedDerivedViewPort>;
    fn integration_handle(&self) -> WorthQueryPrimaryGraphIntegrationHandle;
    fn product_read_session_port(
        &self,
    ) -> crate::domain_computation::provider_session::WorthQueryGraphReadOwnerPort;
    fn preflight_home_retirement(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), WorthQueryHomeRetirementDenial>;
    fn advance_home_retirement(
        &mut self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        native: &RelationalRuntime,
    ) -> Result<WorthQueryOperationHomeRetirementProgress, WorthQueryHomeRetirementDenial>;
    fn with_runtime<T>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        read: impl FnOnce(&RelationalRuntime) -> T,
    ) -> T;
}

impl PrimaryGraphInternalPort for WorthQueryPrimaryGraph {
    fn from_installed_native(
        runtime_authority: WorthQueryRuntimeAuthorityIdentity,
        binding_identity: ApplicationSchemaBindingIdentity,
        layout: Arc<WorthQueryPrimaryGraphLayout>,
        runtime: RelationalRuntime,
        invalidation_resources: WorthQueryInvalidationResources,
        managed_views: Arc<dyn ManagedDerivedViewPort>,
    ) -> Self {
        Self::from_installed_native(
            runtime_authority,
            binding_identity,
            layout,
            runtime,
            invalidation_resources,
            managed_views,
        )
    }

    fn from_installed_source(
        runtime_authority: WorthQueryRuntimeAuthorityIdentity,
        binding_identity: ApplicationSchemaBindingIdentity,
        layout: Arc<WorthQueryPrimaryGraphLayout>,
        source_owner: PrimaryGraphSourceCustody,
    ) -> Self {
        Self::from_installed_source(runtime_authority, binding_identity, layout, source_owner)
    }

    fn with_workflow_retention(self, workflow_retention: Arc<dyn WorkflowRetentionPort>) -> Self {
        Self::with_workflow_retention(self, workflow_retention)
    }

    fn install_readings(&mut self, readings: Option<WorthQueryReadingTable>) {
        self.installation_contract_digest =
            super::super::ordinary_read::reading_table::installed_contract_digest(
                &self.binding_identity,
                readings.as_ref(),
            );
        self.readings = readings.map(Arc::new);
    }

    fn bind_truth_partition(&mut self, role: worth_foundational::facade::TruthPartitionRole) {
        Self::bind_truth_partition(self, role)
    }

    fn runtime_authority(&self) -> WorthQueryRuntimeAuthorityIdentity {
        Self::runtime_authority(self)
    }

    fn relational_runtime_instance_id(&self) -> u64 {
        Self::relational_runtime_instance_id(self)
    }

    fn layout(&self) -> &WorthQueryPrimaryGraphLayout {
        Self::layout(self)
    }

    fn retain_layout(&self) -> Arc<WorthQueryPrimaryGraphLayout> {
        Self::retain_layout(self)
    }

    fn layout_ref(&self) -> &Arc<WorthQueryPrimaryGraphLayout> {
        &self.layout
    }

    fn application_publication_ref(&self) -> Option<&Arc<ApplicationPublication>> {
        self.application_publication.as_ref()
    }

    fn take_installation_application_publication(&mut self) -> Option<Arc<ApplicationPublication>> {
        assert!(!matches!(
            self.application_publication,
            ApplicationPublicationSlot::Transition(_)
        ));
        match std::mem::take(&mut self.application_publication) {
            ApplicationPublicationSlot::Installed(publication) => Some(publication),
            ApplicationPublicationSlot::Unbound => None,
            ApplicationPublicationSlot::Transition(_) => {
                unreachable!("the transition slot remains shared until promotion")
            }
        }
    }

    fn set_application_publication(&mut self, publication: Option<Arc<ApplicationPublication>>) {
        assert!(!matches!(
            self.application_publication,
            ApplicationPublicationSlot::Transition(_)
        ));
        self.application_publication = publication
            .map(ApplicationPublicationSlot::Installed)
            .unwrap_or_default();
    }

    fn managed_derived_views(&self) -> Arc<dyn ManagedDerivedViewPort> {
        Self::managed_derived_views(self)
    }

    fn integration_handle(&self) -> WorthQueryPrimaryGraphIntegrationHandle {
        Self::integration_handle(self)
    }

    fn product_read_session_port(
        &self,
    ) -> crate::domain_computation::provider_session::WorthQueryGraphReadOwnerPort {
        Self::product_read_session_port(self)
    }

    fn preflight_home_retirement(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), WorthQueryHomeRetirementDenial> {
        Self::preflight_home_retirement(self, request)
    }

    fn advance_home_retirement(
        &mut self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        native: &RelationalRuntime,
    ) -> Result<WorthQueryOperationHomeRetirementProgress, WorthQueryHomeRetirementDenial> {
        Self::advance_home_retirement(self, request, native)
    }

    fn with_runtime<T>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        read: impl FnOnce(&RelationalRuntime) -> T,
    ) -> T {
        Self::with_runtime(self, execution, read)
    }
}
