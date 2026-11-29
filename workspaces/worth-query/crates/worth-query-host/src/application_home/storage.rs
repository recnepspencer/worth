//! Storage inspection and custody for the owning Home.

use super::WorthQueryApplicationHome;
use worth_execution::ExecutionRequest;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::application_home_integration::{
    home_world_ports, WorthQueryRetainedStorageDiagnostics,
    WorthQueryRetainedStorageDiagnosticsDenial,
};
use worth_query_execution::facade::product::WorthQueryProductBranch;
pub use worth_relational::facade::inspection::{
    RelationalMvccCostScope, RelationalMvccCounterObservation, ResidencyPressureSnapshot,
};
use worth_runtime_world::facade::RuntimeWorldFrontierRetention;

mod frontier_pins;
pub use frontier_pins::{
    HomeFrontierPins, HomeRootManifest, LeaseState, LeaseTransition, NestedDropPolicy, PinId,
    PinScope, PinSpec,
};

pub use worth_store_application::facade::{
    ApplicationHomeReclaimStopped, ApplicationHomeScrub, ApplicationHomeScrubDenial,
    ApplicationHomeStorage, BlobFacadeDenial, ManagedPhysicalIntegrityScrubProgress,
    ManagedPhysicalIntegrityScrubRequest, PhysicalBlobFacade, PhysicalReclaimBudget,
    PhysicalReclaimPass,
};

/// Borrowed storage capabilities of this Home.
pub struct HomeStorage<'home, Schema, Program> {
    home: &'home WorthQueryApplicationHome<Schema, Program>,
}

impl<Schema, Program> WorthQueryApplicationHome<Schema, Program> {
    pub fn storage(&self) -> HomeStorage<'_, Schema, Program> {
        HomeStorage { home: self }
    }
}

impl<'home, Schema, Program> HomeStorage<'home, Schema, Program> {
    /// Physical blobs, reclamation, and scrubbing for a Directory Home.
    fn directory(&self) -> Option<ApplicationHomeStorage<'home>> {
        self.home.directory.as_ref().map(|home| home.storage())
    }

    /// Borrow selected blob access when a physical Store is installed.
    pub fn blobs(&self) -> Result<Option<PhysicalBlobFacade<'home>>, BlobFacadeDenial> {
        self.directory().map(|storage| storage.blobs()).transpose()
    }

    /// Run one funded reclamation pass on the installed physical Store.
    pub fn reclaim_within_budget(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        budget: PhysicalReclaimBudget,
    ) -> Result<Option<PhysicalReclaimPass>, ApplicationHomeReclaimStopped> {
        self.directory()
            .map(|storage| storage.reclaim_within_budget(execution, budget))
            .transpose()
    }

    /// Open a bounded scrub over Store-issued integrity targets.
    pub fn scrub(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        request: ManagedPhysicalIntegrityScrubRequest,
    ) -> Result<Option<ApplicationHomeScrub>, ApplicationHomeScrubDenial> {
        self.directory()
            .map(|storage| storage.scrub(execution, request))
            .transpose()
    }

    /// Borrow the Directory Store's request-funded durable frontier pin owner.
    pub fn durable_frontier_retention(&self) -> Option<HomeFrontierPins> {
        self.directory()
            .map(|storage| HomeFrontierPins::new(storage.frontier_retention()))
    }
}

impl<'home, Schema: ApplicationSchema, Program> HomeStorage<'home, Schema, Program> {
    /// Borrow the World-installed frontier retention owner for a memory Home.
    pub fn memory_frontier_retention(&self) -> Option<RuntimeWorldFrontierRetention<'home>> {
        home_world_ports(self.home.graph_runtime()).memory_frontier_retention()
    }

    /// Capture the Native counters of this Home's selected product branch.
    pub fn capture_mvcc_counters(
        &self,
        scope: &WorthQueryRequestScope,
        branch: WorthQueryProductBranch,
    ) -> Result<RelationalMvccCostScope, WorthQueryRetainedStorageDiagnosticsDenial> {
        let graph = self.home.graph_runtime();
        graph
            .with_application_advancement(scope, |phase| {
                graph.capture_storage_counter_scope(&phase, branch)
            })
            .map_err(WorthQueryRetainedStorageDiagnosticsDenial::Advancement)?
    }

    /// Observe branch-attributed counter deltas since an admitted baseline.
    pub fn observe_mvcc_counters(
        &self,
        scope: &WorthQueryRequestScope,
        baseline: &RelationalMvccCostScope,
    ) -> Result<RelationalMvccCounterObservation, WorthQueryRetainedStorageDiagnosticsDenial> {
        let graph = self.home.graph_runtime();
        graph
            .with_application_advancement(scope, |phase| {
                graph.observe_storage_counters(&phase, baseline)
            })
            .map_err(WorthQueryRetainedStorageDiagnosticsDenial::Advancement)?
    }

    pub fn bridge_policy_provenance(
        &self,
    ) -> worth_runtime_bridge::facade::BridgePolicyProvenanceReport {
        self.home.graph_runtime().bridge_policy_provenance_report()
    }

    /// Observe retained authoritative storage and live branch sharing without
    /// loading cold owner storage.
    pub fn inspect_retained_storage(
        &self,
        scope: &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
    ) -> Result<WorthQueryRetainedStorageDiagnostics, WorthQueryRetainedStorageDiagnosticsDenial>
    {
        let graph = self.home.graph_runtime();
        graph
            .with_application_advancement(scope, |phase| graph.inspect_retained_storage(&phase))
            .map_err(WorthQueryRetainedStorageDiagnosticsDenial::Advancement)?
    }
}
