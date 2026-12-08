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

mod frontier_pins;
pub use frontier_pins::{
    FrontierPinPage, HomeFrontierPins, HomeRootManifest, LeaseState, LeaseTransition,
    NestedDropPolicy, PinId, PinScope, PinSpec,
};

pub use worth_store_application::facade::{
    AchievedDurability, StorageBudgetConfig, StorageBudgetEnvelope, StoreCommitDurability,
    WalGroupCommitPolicy,
};
pub use worth_store_application::facade::{
    ApplicationHomeReclaimStopped, ApplicationHomeScrub, ApplicationHomeScrubDenial,
    ApplicationHomeStorage, ManagedPhysicalIntegrityScrubProgress,
    ManagedPhysicalIntegrityScrubRequest, MediaCounterObserver, MediaCounterSnapshot,
    PhysicalReclaimBudget, PhysicalReclaimPass, RelationalStoreColdReadCounters,
};
pub use worth_store_application::facade::{
    BlobError, BlobEtag, BlobHead, BlobKey, BlobListPage, BlobNamespace, BlobPutOptions,
    BlobReader, BlobReclaimReport, BlobStore, BlobWritePrecondition, BlobWriteSession,
    IntegrityFinding, PhysicalArtifactScope, PhysicalByteRange, PhysicalDamageCause,
    PhysicalIntegrityRejection, ScrubBudget, ScrubCursor, ScrubStepDenial, ScrubStepReport,
};

/// Borrowed storage capabilities of this Home.
pub struct HomeStorage<'home, Schema, Program> {
    home: &'home WorthQueryApplicationHome<Schema, Program>,
}

impl<Schema, Program> WorthQueryApplicationHome<Schema, Program> {
    /// Store and read named binary objects on this Home.
    pub fn blobs(&self) -> Result<BlobStore<'_>, BlobError> {
        match self.directory.as_ref() {
            Some(home) => home.blobs(),
            None => Ok(
                BlobStore::memory(self.memory_blobs.get_or_init(Default::default))
                    .for_application(),
            ),
        }
    }

    pub(crate) fn relational_blob_store(&self) -> Result<BlobStore<'_>, BlobError> {
        match self.directory.as_ref() {
            Some(home) => home.relational_blob_store(),
            None => BlobStore::memory(self.memory_blobs.get_or_init(Default::default))
                .for_relational_staging(),
        }
    }

    pub(crate) fn relational_blob_staging_bytes(&self) -> u64 {
        self.inner.blob_staging_bytes
    }

    pub fn storage(&self) -> HomeStorage<'_, Schema, Program> {
        HomeStorage { home: self }
    }
}

impl<'home, Schema, Program> HomeStorage<'home, Schema, Program> {
    /// Access the Directory Home's physical maintenance.
    fn directory(&self) -> Option<ApplicationHomeStorage<'home>> {
        self.home.directory.as_ref().map(|home| home.storage())
    }

    pub(crate) fn durable_retention(
        &self,
    ) -> Option<worth_store_application::facade::DurableHomeRetention> {
        self.directory().map(|storage| storage.frontier_retention())
    }

    /// Physical demand from the selected Relational checkpoint and journal.
    pub fn relational_cold_reads(&self) -> Option<RelationalStoreColdReadCounters> {
        self.directory()
            .map(|storage| storage.relational_cold_reads())
    }

    /// Read-only causal counters of the Store media a Directory Home serves
    /// (files created, file and directory flushes by strength, replacements,
    /// writes). `None` for a Memory Home. Grants no authority.
    pub fn media_counter_observer(&self) -> Option<MediaCounterObserver> {
        self.directory()
            .map(|storage| storage.media_counter_observer())
    }

    /// Active blob leases, attempt staging I/O entries, and leases reaped at open.
    pub fn blob_attempt_lease_activity(&self) -> Option<(usize, u64, usize)> {
        self.home.global.as_ref()?.world().blob_staging().attempt_lease_activity()
    }

    /// Number of governed field reads admitted to the Store blob endpoint.
    /// A disclosure refusal does not reach the endpoint.
    pub fn blob_reader_open_count(&self) -> u64 {
        self.home.global.as_ref().map_or(0, |global| {
            global.world().blob_staging().blob_reader_open_count()
        })
    }

    /// Observe admitted blob reads without extending the Home's lifetime.
    pub fn blob_reader_open_observer(
        &self,
    ) -> impl Fn() -> u64 + Send + Sync + use<Schema, Program> {
        let read = self
            .home
            .global
            .as_ref()
            .map(|global| global.world().blob_staging().observe_blob_reader_opens());
        move || read.as_ref().map_or(0, |read| read())
    }

    /// Chooses whether a plain mutation's owner entries share one WAL member
    /// (the default) or publish one member each. No effect on a Memory Home.
    pub fn set_journal_coalescing(&self, enabled: bool) {
        if let Some(storage) = self.directory() {
            storage.set_journal_coalescing(enabled);
        }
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

    /// Advance a bounded media-integrity pass. `None` for a Memory Home.
    /// Pass the returned cursor back to the same Home to continue.
    pub fn scrub_step(
        &self,
        cursor: Option<ScrubCursor>,
        budget: ScrubBudget,
    ) -> Result<Option<ScrubStepReport>, ScrubStepDenial> {
        self.directory()
            .map(|storage| storage.scrub_step(cursor, budget))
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
}

impl<'home, Schema: ApplicationSchema, Program> HomeStorage<'home, Schema, Program> {
    /// Borrow the selected Home's frontier pin owner. Directory pins survive
    /// reopen, while Memory pins belong to the currently serving Home.
    pub fn frontier_pins(&self) -> Option<HomeFrontierPins<'home>> {
        if let Some(storage) = self.directory() {
            return Some(HomeFrontierPins::directory(storage.frontier_retention()));
        }
        home_world_ports(self.home.graph_runtime())
            .memory_frontier_retention()
            .map(HomeFrontierPins::memory)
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
