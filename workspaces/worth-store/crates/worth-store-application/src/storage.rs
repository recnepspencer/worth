//! Physical maintenance on the Store selected by an admitted application Home.
mod signal_overlay_reclaim;
use worth_execution::{ExecutionRequest, WorkCeilingDenial};
pub use worth_store::physical_runtime::{
    BlobFacadeDenial, ManagedPhysicalIntegrityScrubHandle, ManagedPhysicalIntegrityScrubProgress,
    ManagedPhysicalIntegrityScrubRequest, MediaCounterObserver, MediaCounterSnapshot,
    PhysicalBlobFacade, PhysicalIntegrityScrubCancellation, PhysicalIntegrityScrubRequestDenial,
    PhysicalReclaimBudget, PhysicalReclaimPass,
};

pub use worth_store::physical_runtime::{
    IntegrityFinding, PhysicalArtifactScope, PhysicalByteRange, PhysicalDamageCause,
    PhysicalIntegrityRejection, ScrubBudget, ScrubCursor, ScrubStepDenial, ScrubStepReport,
};

pub use worth_store_relational::RelationalStoreColdReadCounters;

pub struct ApplicationHomeStorage<'home> {
    pub(crate) context: &'home crate::home_context::HomeContext,
    pub(crate) relational: &'home worth_store_relational::RelationalStoreSection,
    pub(crate) world_checkpoint: Option<worth_runtime_world::facade::WorldCheckpointPort>,
}

#[derive(Debug)]
pub enum ApplicationHomeScrubDenial {
    Request(WorkCeilingDenial),
    Admission(PhysicalIntegrityScrubRequestDenial),
}

#[derive(Debug)]
pub struct ApplicationHomeReclaimStopped {
    pub retired_artifacts: u64,
    pub retired_bytes: u64,
    pub cause: WorkCeilingDenial,
}

pub struct ApplicationHomeScrub {
    handle: ManagedPhysicalIntegrityScrubHandle,
}

impl<'home> ApplicationHomeStorage<'home> {
    /// Activity and residency of the live physical frame cache.
    pub fn cache_stats(&self) -> worth_store::physical_runtime::FrameCacheStats {
        self.context.serving.cache_stats()
    }

    /// The storage budget admitted when this Directory Home opened.
    pub fn storage_budget(&self) -> worth_store::physical_runtime::StorageBudgetEnvelope {
        self.context.serving.storage_budget()
    }

    /// Borrow the Store's bounded blob ingest and selected-read facade.
    pub fn blobs(&self) -> Result<PhysicalBlobFacade<'home>, BlobFacadeDenial> {
        self.context.serving.blobs()
    }

    /// Read-only causal counters of the Store media this Home serves:
    /// files created, full and barrier file flushes, directory flushes,
    /// replacements and per-role bytes. The observer grants no authority and
    /// stays readable after the Home closes, so close cost is observable too.
    pub fn media_counter_observer(&self) -> MediaCounterObserver {
        self.context.serving.media_counter_observer()
    }

    /// Physical demand from the selected Relational checkpoint and journal.
    pub fn relational_cold_reads(&self) -> RelationalStoreColdReadCounters {
        self.relational.cold_storage_reads()
    }

    /// Whether one plain mutation's owner entries share one WAL member (the
    /// default) or each publish as its own member, as a non-plain mutation's
    /// do. Turning coalescing off first publishes everything staged. Either
    /// policy commits the same entries, in the same order, with the same
    /// receipts; only the number of WAL members differs.
    pub fn set_journal_coalescing(&self, enabled: bool) {
        self.context.serving.set_journal_coalescing(enabled);
    }

    /// Retains the exact selected Native, Signal, World, and branch frontier.
    pub fn frontier_retention(&self) -> crate::home_retention::DurableHomeRetention {
        self.context.frontier_retention()
    }

    /// Reclaim displaced storage with a request checkpoint at each step.
    pub fn reclaim_within_budget(
        &self,
        request: &ExecutionRequest<'_, '_>,
        budget: PhysicalReclaimBudget,
    ) -> Result<PhysicalReclaimPass, ApplicationHomeReclaimStopped> {
        let pass = self
            .context
            .serving
            .reclaim_within_request(request, budget)?;
        self.reclaim_discarded_signal_overlays(request, budget, pass)
    }

    /// Advance a diagnostic pass over the selected physical Store.
    pub fn scrub_step(
        &self,
        cursor: Option<ScrubCursor>,
        budget: ScrubBudget,
    ) -> Result<ScrubStepReport, ScrubStepDenial> {
        self.context.serving.scrub_step(cursor, budget)
    }

    /// Start a bounded diagnostic session on explicit Store-issued targets.
    pub fn scrub(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        request: ManagedPhysicalIntegrityScrubRequest,
    ) -> Result<ApplicationHomeScrub, ApplicationHomeScrubDenial> {
        let targets = request.targets().len() as u64;
        let (admission, _) = execution
            .run_native_with_checkpoint(|context| {
                if context.has_accounting() {
                    context.checkpoint(targets)
                } else {
                    context.poll()
                }
            })
            .map_err(ApplicationHomeScrubDenial::Request)?;
        admission
            .map_err(WorkCeilingDenial::Stopped)
            .map_err(ApplicationHomeScrubDenial::Request)?;
        let handle = self
            .context
            .serving
            .start_physical_integrity_scrub(request)
            .map_err(ApplicationHomeScrubDenial::Admission)?;
        Ok(ApplicationHomeScrub { handle })
    }
}

impl From<(PhysicalReclaimPass, WorkCeilingDenial)> for ApplicationHomeReclaimStopped {
    fn from((pass, cause): (PhysicalReclaimPass, WorkCeilingDenial)) -> Self {
        Self {
            retired_artifacts: pass.retired_artifacts,
            retired_bytes: pass.retired_bytes,
            cause,
        }
    }
}

impl ApplicationHomeScrub {
    pub fn next_window(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<ManagedPhysicalIntegrityScrubProgress, WorkCeilingDenial> {
        self.handle.next_window_in(execution)
    }

    pub fn cancellation(&self) -> PhysicalIntegrityScrubCancellation {
        self.handle.cancellation()
    }
}
