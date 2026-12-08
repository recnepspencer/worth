//! One Home owns its automatic allowance, independent of the calling composition.
mod background;
mod panic_boundary;
mod worker;
use super::{
    ApplicationHomeCheckpoint as Summary, ApplicationHomeCheckpointDenial as Denial,
    ApplicationHomeCheckpointLimits as Limits, ApplicationHomeCheckpointOperation,
    MaintenanceExecutionMode,
};
use background::BackgroundUpkeep;
use background::UpkeepSignal;
use std::sync::{Arc, Mutex, OnceLock};
use worker::MaintenanceWorker;
use worth_store::physical_runtime::PhysicalCommittedBacklogFailure;

pub(super) fn control_memory_bytes() -> Result<std::num::NonZeroU64, Denial> {
    MaintenanceWorker::control_memory_bytes()
}

#[derive(Debug)]
pub enum ApplicationHomeCheckpointMaintenanceDenial {
    Unavailable,
    Busy,
    WorkerCreation(std::io::ErrorKind),
    WorkerPanicked,
    /// Uncovered WAL reached the hard bound and a completed background
    /// checkpoint did not bring it back under: debt is never laundered.
    BackpressureExceeded,
    /// Upkeep could not publish the WAL-first committed backlog.
    CommittedBacklog(PhysicalCommittedBacklogFailure),
}

#[derive(Debug, Clone, Copy)]
enum UpkeepFailure {
    WorkerPanicked,
    PublicationStopped,
}

impl UpkeepFailure {
    fn denial(self) -> Denial {
        use ApplicationHomeCheckpointMaintenanceDenial as Maintenance;
        Denial::Maintenance(match self {
            Self::WorkerPanicked => Maintenance::WorkerPanicked,
            Self::PublicationStopped => {
                Maintenance::CommittedBacklog(PhysicalCommittedBacklogFailure::PublicationStopped)
            }
        })
    }
}
#[derive(Debug, Default)]
pub(super) struct CheckpointMaintenance {
    worker: Mutex<Option<Arc<MaintenanceWorker>>>,
    upkeep: Mutex<Option<BackgroundUpkeep>>,
    retired_failure: OnceLock<UpkeepFailure>,
}
impl CheckpointMaintenance {
    pub(super) fn install(
        &self,
        operation: &ApplicationHomeCheckpointOperation,
        limits: Limits,
    ) -> Result<(), Denial> {
        let mut worker = self
            .worker
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if worker.is_some() {
            return Err(Denial::Maintenance(
                ApplicationHomeCheckpointMaintenanceDenial::Busy,
            ));
        }
        // The worker's own root admits its Arc/control bill before allocation.
        let installed = Arc::new(MaintenanceWorker::install(limits)?);
        if limits.maintenance_mode() == MaintenanceExecutionMode::BackgroundBounded {
            let drain = operation
                .delegate_committed_backlog_drain()
                .ok_or(Denial::Maintenance(
                    ApplicationHomeCheckpointMaintenanceDenial::Busy,
                ))?;
            let upkeep = BackgroundUpkeep::start(
                installed.clone(),
                operation.upkeep_source(),
                limits.effective_hard_wal_backpressure_bytes(operation.storage_budget()),
                drain,
            )?;
            *self
                .upkeep
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = Some(upkeep);
        }
        *worker = Some(installed);
        Ok(())
    }
    fn worker(&self, limits: Limits) -> Result<Arc<MaintenanceWorker>, Denial> {
        let mut worker = self
            .worker
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(original) = worker.as_ref() {
            return Ok(original.clone());
        }
        let original = Arc::new(MaintenanceWorker::install(limits)?);
        *worker = Some(original.clone());
        Ok(original)
    }
    pub(super) fn is_active(&self) -> bool {
        self.worker
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            .is_some_and(|worker| worker.is_active())
    }
    /// The live background upkeep, absent in synchronous mode or once retired.
    pub(super) fn upkeep(&self) -> Option<Arc<UpkeepSignal>> {
        self.upkeep
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            .map(BackgroundUpkeep::signal)
    }
    /// Stop and join background upkeep, draining its in-flight cycle. Later
    /// automatic upkeep runs synchronously. Terminal failures stay reported.
    pub(super) fn retire_upkeep(&self) -> Result<(), Denial> {
        self.retire(false);
        self.health()
    }
    /// Abnormal Home drop: the in-flight cycle is cancelled, never drained,
    /// and its attempt stays for reopen recovery. Both threads are still joined.
    fn retire_upkeep_for_drop(&self) {
        self.retire(true);
    }
    fn retire(&self, cancel: bool) {
        let upkeep = self
            .upkeep
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        if let Some(upkeep) = upkeep
            && let Some(failure) = upkeep.retire(cancel)
        {
            let _ = self.retired_failure.set(failure);
        }
    }
    /// Terminal worker failures survive retirement.
    pub(super) fn health(&self) -> Result<(), Denial> {
        self.retired_failure
            .get()
            .map_or(Ok(()), |failure| Err(failure.denial()))
    }
    pub(super) fn capture(
        &self,
        operation: &ApplicationHomeCheckpointOperation,
        limits: Limits,
    ) -> Result<Summary, Denial> {
        // Close joins upkeep first: no background cycle runs beside or after
        // the close capture. A bare Store Home uses finite defaults; an
        // installed Host allowance always wins.
        self.retire_upkeep()?;
        self.worker(limits)?.capture_for_close(operation)
    }
    pub(super) fn advance(
        &self,
        operation: &ApplicationHomeCheckpointOperation,
        limits: Limits,
    ) -> Result<Option<Summary>, Denial> {
        self.health()?;
        self.worker(limits)?.advance(operation)
    }
}
impl Drop for CheckpointMaintenance {
    /// Fallback for an owner released without its Home's drop guard.
    fn drop(&mut self) {
        self.retire_upkeep_for_drop();
    }
}

impl super::owner::HomeCheckpointOwner {
    /// Stop and join this Home's background upkeep, draining its in-flight
    /// cycle; terminal failures are recorded and reported.
    pub(crate) fn retire_background_upkeep(&self) -> Result<(), Denial> {
        self.maintenance.retire_upkeep()
    }
}

/// Declared first in its Home so it drops before every other Home part: a
/// Home dropped without close cancels and joins its upkeep threads here,
/// even while an in-flight cycle holds its own checkpoint-owner reference.
pub(crate) struct HomeUpkeepDropGuard(Arc<super::owner::HomeCheckpointOwner>);
impl HomeUpkeepDropGuard {
    pub(crate) fn new(owner: &Arc<super::owner::HomeCheckpointOwner>) -> Self {
        Self(Arc::clone(owner))
    }
}
impl Drop for HomeUpkeepDropGuard {
    fn drop(&mut self) {
        self.0.maintenance.retire_upkeep_for_drop();
    }
}
