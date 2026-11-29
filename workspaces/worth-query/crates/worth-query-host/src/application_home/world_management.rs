//! Request-funded inspection and settlement against the Home's installed World.
use super::DurableHistoricalBasisStore;
use super::{ApplicationHomeCloseDenial, WorthQueryApplicationHome};
use std::num::NonZeroUsize;
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::application_home_integration::{
    fork_home_retained_branch, home_world_ports, WorthQueryRetainedBranchForkDenial,
};
use worth_query_execution::facade::product::WorthQueryProductBranchCreationOutcome;
use worth_relational::facade::config::ResidencyBudget;
use worth_runtime_world::facade::HistoricalReadDenial;
use worth_runtime_world::facade::{
    CompositeHistoryCatalogDenial, InstalledProductBranches, ObservedProductBranches,
    ProductBranchCreationIntent, ProductBranchHistoryTraversal, ProductBranchIncarnation,
    ProductBranchInventoryDenial, ProductBranchObservation, ProductUnpublishedOwnerEffects,
    ProductUnpublishedRecoveryHandle, RecoveryContinuationContract,
    RuntimeWorldBranchAdmissionDenial, RuntimeWorldCancellationToken,
    RuntimeWorldFrontierRetention, RuntimeWorldFundedPublicationPage,
    RuntimeWorldPublicationCursor, RuntimeWorldRecoveryRequestDenial, RuntimeWorldRetentionEntry,
    RuntimeWorldRetentionInspectionDenial, RuntimeWorldRetentionKey, RuntimeWorldServiceDenial,
};

impl<Schema: ApplicationSchema, Program> WorthQueryApplicationHome<Schema, Program> {
    /// Borrow a World-installed physical frontier retention owner, if available.
    pub fn frontier_retention(&self) -> Option<RuntimeWorldFrontierRetention<'_>> {
        home_world_ports(self.primary_graph()).memory_frontier_retention()
    }

    pub fn installed_product_branches(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<InstalledProductBranches, RuntimeWorldServiceDenial<ProductBranchInventoryDenial>>
    {
        home_world_ports(self.primary_graph())
            .observation_port()
            .installed_product_branches(request)
    }

    /// Retain exact branch bases when an operation needs an original observation.
    pub fn observe_installed_product_branches(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<ObservedProductBranches, RuntimeWorldServiceDenial<ProductBranchInventoryDenial>>
    {
        home_world_ports(self.primary_graph())
            .observation_port()
            .observe_installed_product_branches(request)
    }

    pub fn trace_product_branch_ancestry(
        &self,
        request: &ExecutionRequest<'_, '_>,
        occurrence: ProductBranchIncarnation,
        maximum: Option<NonZeroUsize>,
    ) -> Result<
        ProductBranchHistoryTraversal,
        RuntimeWorldServiceDenial<RuntimeWorldBranchAdmissionDenial>,
    > {
        home_world_ports(self.primary_graph())
            .observation_port()
            .trace_product_branch_ancestry(request, occurrence, maximum)
    }

    pub fn continue_product_branch_ancestry(
        &self,
        request: &ExecutionRequest<'_, '_>,
        previous: &ProductBranchHistoryTraversal,
        maximum: Option<NonZeroUsize>,
    ) -> Result<
        ProductBranchHistoryTraversal,
        RuntimeWorldServiceDenial<RuntimeWorldBranchAdmissionDenial>,
    > {
        home_world_ports(self.primary_graph())
            .observation_port()
            .continue_product_branch_ancestry(request, previous, maximum)
    }

    /// Fork both components from the supplied retained observation.
    pub fn fork_retained_branch(
        &self,
        request: &ExecutionRequest<'_, '_>,
        source: &ProductBranchObservation,
        intent: ProductBranchCreationIntent,
        cancellation: &RuntimeWorldCancellationToken,
    ) -> Result<WorthQueryProductBranchCreationOutcome, WorthQueryRetainedBranchForkDenial> {
        fork_home_retained_branch(self.primary_graph(), request, source, intent, cancellation)
    }

    pub fn inspect_world_retention(
        &self,
        request: &ExecutionRequest<'_, '_>,
        key: &RuntimeWorldRetentionKey,
    ) -> Result<
        Option<RuntimeWorldRetentionEntry>,
        RuntimeWorldServiceDenial<RuntimeWorldRetentionInspectionDenial>,
    > {
        home_world_ports(self.primary_graph())
            .inspection_port()
            .inspect_retention_with_request(request, key)
    }

    pub fn performed_publication_page(
        &self,
        request: &ExecutionRequest<'_, '_>,
        after: Option<&RuntimeWorldPublicationCursor>,
        maximum: NonZeroUsize,
    ) -> Result<
        RuntimeWorldFundedPublicationPage,
        RuntimeWorldServiceDenial<CompositeHistoryCatalogDenial>,
    > {
        home_world_ports(self.primary_graph())
            .inspection_port()
            .performed_publication_page_with_request(request, after, maximum)
    }

    /// Inspect World admission without beginning Home close.
    pub fn close_blockers(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), ApplicationHomeCloseDenial> {
        match &self.directory {
            Some(directory) => {
                request
                    .consult()
                    .map_err(ApplicationHomeCloseDenial::Execution)?;
                directory.preflight_world_close(request)
            }
            None => home_world_ports(self.primary_graph())
                .memory_close_blockers(request)
                .map_err(ApplicationHomeCloseDenial::World),
        }
    }

    pub fn inspect_world_effects(
        &self,
        request: &ExecutionRequest<'_, '_>,
        handle: &ProductUnpublishedRecoveryHandle,
    ) -> Result<ProductUnpublishedOwnerEffects, RuntimeWorldRecoveryRequestDenial> {
        home_world_ports(self.primary_graph())
            .recovery_port()
            .inspect_effects_with_request(request, handle)
    }

    pub fn continue_world_effects(
        &self,
        request: &ExecutionRequest<'_, '_>,
        effects: ProductUnpublishedOwnerEffects,
    ) -> Result<RecoveryContinuationContract, RuntimeWorldRecoveryRequestDenial> {
        home_world_ports(self.primary_graph())
            .recovery_port()
            .continue_effects_with_request(request, effects)
    }
}

impl<Schema, Program> WorthQueryApplicationHome<Schema, Program> {
    /// Opens the original Directory historical-basis catalog under the caller's request.
    pub fn historical_basis_store(
        &self,
        request: &ExecutionRequest<'_, '_>,
        budget: ResidencyBudget,
    ) -> Result<Option<DurableHistoricalBasisStore>, HistoricalReadDenial> {
        request
            .consult()
            .map_err(|_| HistoricalReadDenial::RequestStopped)?;
        self.durable_historical_basis_store(budget).transpose()
    }

    /// Reconcile persisted historical-basis catalog state on the same Directory Home.
    pub fn recover_persisted_historical_basis_catalog(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Option<Vec<String>>, HistoricalReadDenial> {
        request
            .consult()
            .map_err(|_| HistoricalReadDenial::RequestStopped)?;
        self.directory
            .as_ref()
            .map(|directory| directory.recover_persisted_historical_basis_catalog())
            .transpose()
    }
}
