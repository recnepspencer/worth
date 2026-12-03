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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use worker::MaintenanceWorker;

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
}
#[derive(Debug, Default)]
pub(super) struct CheckpointMaintenance {
    worker: Mutex<Option<Arc<MaintenanceWorker>>>,
    upkeep: Mutex<Option<BackgroundUpkeep>>,
    upkeep_panicked: AtomicBool,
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
            let upkeep = BackgroundUpkeep::start(installed.clone(), operation.upkeep_source())?;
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
    /// automatic upkeep runs synchronously. A panicked worker stays reported.
    pub(super) fn retire_upkeep(&self) -> Result<(), Denial> {
        let upkeep = self
            .upkeep
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        if let Some(upkeep) = upkeep
            && upkeep.retire(false).is_err()
        {
            self.upkeep_panicked.store(true, Ordering::Release);
        }
        if self.upkeep_panicked.load(Ordering::Acquire) {
            return Err(Denial::Maintenance(
                ApplicationHomeCheckpointMaintenanceDenial::WorkerPanicked,
            ));
        }
        Ok(())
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
        self.worker(limits)?.advance(operation)
    }
}
impl Drop for CheckpointMaintenance {
    /// A Home dropped without close still joins its thread; the in-flight
    /// cycle is cancelled and its attempt stays for reopen recovery.
    fn drop(&mut self) {
        if let Some(upkeep) = self
            .upkeep
            .get_mut()
            .unwrap_or_else(|error| error.into_inner())
            .take()
        {
            let _ = upkeep.retire(true);
        }
    }
}
