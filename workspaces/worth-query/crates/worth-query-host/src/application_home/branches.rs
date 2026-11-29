//! Product branch inventory, ancestry, and retained fork admission.

use std::num::NonZeroUsize;

use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::{
    application_home_integration::{
        fork_home_retained_branch, home_world_ports, WorthQueryRetainedBranchForkDenial,
    },
    product::WorthQueryProductBranchCreationOutcome,
};
use worth_runtime_world::facade::{
    InstalledProductBranches, ObservedProductBranches, ProductBranchCreationIntent,
    ProductBranchHistoryTraversal, ProductBranchIncarnation, ProductBranchInventoryDenial,
    ProductBranchObservation, RuntimeWorldBranchAdmissionDenial, RuntimeWorldCancellationToken,
    RuntimeWorldServiceDenial,
};

use super::WorthQueryApplicationHome;

mod previews;
mod programs;

/// Borrowed branch capabilities of an installed Home.
pub struct HomeBranches<'home, Schema, Program> {
    home: &'home WorthQueryApplicationHome<Schema, Program>,
}

impl<Schema, Program> WorthQueryApplicationHome<Schema, Program> {
    pub fn branches(&self) -> HomeBranches<'_, Schema, Program> {
        HomeBranches { home: self }
    }
}

impl<Schema: ApplicationSchema, Program> HomeBranches<'_, Schema, Program> {
    pub fn installed_product_branches(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<InstalledProductBranches, RuntimeWorldServiceDenial<ProductBranchInventoryDenial>>
    {
        home_world_ports(self.home.graph_runtime())
            .observation_port()
            .installed_product_branches(request)
    }

    /// Retain exact branch bases when an operation needs an original observation.
    pub fn observe_installed_product_branches(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<ObservedProductBranches, RuntimeWorldServiceDenial<ProductBranchInventoryDenial>>
    {
        home_world_ports(self.home.graph_runtime())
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
        home_world_ports(self.home.graph_runtime())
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
        home_world_ports(self.home.graph_runtime())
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
        fork_home_retained_branch(self.home.graph_runtime(), request, source, intent, cancellation)
    }
}
