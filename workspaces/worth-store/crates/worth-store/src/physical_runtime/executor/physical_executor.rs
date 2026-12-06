//! The executor that runs every physical effect on its caller's thread.
//!
//! The only lawful way to obtain a [`CommittedSettlement`] is to cross a
//! commit point here:
//!
//! ```
//! use std::num::NonZeroUsize;
//! use worth_execution::CancellationToken;
//! use worth_store::physical_runtime::executor::*;
//!
//! let limits = IoPermitGateLimits::new(NonZeroUsize::new(2).unwrap(), NonZeroUsize::MIN);
//! let executor = PhysicalExecutor::new(limits);
//! let cancel = CancellationToken::new();
//! let work = AdmissibleWork::new(IoLane::ForegroundCommit, &cancel);
//! let wal = ArtifactId::new(7);
//! let (lsn, settlement) = executor
//!     .cross_commit_point(&work, wal, || Ok(42_u64))
//!     .expect("the commit effect succeeded");
//! executor.begin_shutdown();
//! // Shutdown refuses new work but never committed settlement.
//! assert!(executor.read_at(&work, wal, || Ok(())).is_err());
//! executor
//!     .sync_settled_artifact(&settlement, wal, || Ok(()))
//!     .expect("settlement fails only on media faults");
//! let _ = (lsn, settlement.complete());
//! ```
//!
//! Forging one, or minting it outside the executor, does not compile:
//!
//! ```compile_fail
//! use worth_store::physical_runtime::executor::CommittedSettlement;
//! let forged = CommittedSettlement::mint(1);
//! ```
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_execution::{ExecutionRequest, WorkCeilingDenial};

use super::{
    AdmissibleWork, ArtifactId, ArtifactSyncLock, CommittedSettlement, ExecutorRefusal, IoLane,
    IoPermitGate, IoPermitGateLimits, MaintenanceBudget, MaintenanceScope, MediaFaultError,
    PhysicalIoError,
};

pub struct PhysicalExecutor {
    gate: IoPermitGate,
    locks: ArtifactSyncLock,
    next_settlement: AtomicU64,
}

impl PhysicalExecutor {
    pub fn new(limits: IoPermitGateLimits) -> Self {
        Self {
            gate: IoPermitGate::new(limits),
            locks: ArtifactSyncLock::new(),
            next_settlement: AtomicU64::new(1),
        }
    }

    pub const fn gate(&self) -> &IoPermitGate {
        &self.gate
    }

    pub const fn locks(&self) -> &ArtifactSyncLock {
        &self.locks
    }

    /// A refusable read: a fair permit, then a shared artifact lock.
    pub fn read_at<T>(
        &self,
        work: &AdmissibleWork<'_>,
        artifact: ArtifactId,
        read: impl FnOnce() -> Result<T, MediaFaultError>,
    ) -> Result<T, PhysicalIoError> {
        let permit = self.gate.acquire(work)?;
        let _guard = self.locks.lock_shared(&permit, artifact);
        Ok(read()?)
    }

    /// A refusable in-place overwrite, truncation or reclaim.
    pub fn overwrite_at<T>(
        &self,
        work: &AdmissibleWork<'_>,
        artifact: ArtifactId,
        write: impl FnOnce() -> Result<T, MediaFaultError>,
    ) -> Result<T, PhysicalIoError> {
        let permit = self.gate.acquire(work)?;
        let _guard = self.locks.lock_exclusive(&permit, artifact);
        Ok(write()?)
    }

    /// Runs the effect that linearizes a commit (a WAL append and its
    /// barrier) under a fair permit and a shared lock, and mints its
    /// settlement only once that effect succeeded. Refusal is possible only
    /// before the effect.
    pub fn cross_commit_point<T>(
        &self,
        work: &AdmissibleWork<'_>,
        artifact: ArtifactId,
        commit: impl FnOnce() -> Result<T, MediaFaultError>,
    ) -> Result<(T, CommittedSettlement), PhysicalIoError> {
        let permit = self.gate.acquire(work)?;
        let guard = self.locks.lock_shared(&permit, artifact);
        let committed = commit()?;
        drop(guard);
        drop(permit);
        let id = self.next_settlement.fetch_add(1, Ordering::Relaxed);
        Ok((committed, CommittedSettlement::mint(id)))
    }

    /// Synchronizes `artifact` for a committed settlement. It bypasses
    /// fairness and shutdown and fails only on a media fault.
    pub fn sync_settled_artifact(
        &self,
        settlement: &CommittedSettlement,
        artifact: ArtifactId,
        sync: impl FnOnce() -> Result<(), MediaFaultError>,
    ) -> Result<(), MediaFaultError> {
        let permit = self.gate.acquire_settlement_priority(settlement);
        let _guard = self.locks.lock_shared(&permit, artifact);
        sync()
    }

    /// Retires or overwrites `artifact` for a committed settlement.
    pub fn retire_settled_artifact<T>(
        &self,
        settlement: &CommittedSettlement,
        artifact: ArtifactId,
        retire: impl FnOnce() -> Result<T, MediaFaultError>,
    ) -> Result<T, MediaFaultError> {
        let permit = self.gate.acquire_settlement_priority(settlement);
        let _guard = self.locks.lock_exclusive(&permit, artifact);
        retire()
    }

    /// Grants a maintenance scope to background work, refusing before any
    /// effect when the executor is shutting down or the work is cancelled.
    pub fn enter_maintenance<'a>(
        &'a self,
        work: AdmissibleWork<'a>,
        budget: MaintenanceBudget,
    ) -> Result<MaintenanceScope<'a>, ExecutorRefusal> {
        self.admit_maintenance(&work)?;
        MaintenanceScope::enter(self, work, budget, None, None)
    }

    /// Runs `pass` inside `request`'s native run, its scope bound to the
    /// request's own lease. A leased caller lends its effective lease; a
    /// serial caller has none.
    pub fn run_maintenance_within_request<R>(
        &self,
        request: &ExecutionRequest<'_, '_>,
        pass: impl FnOnce(&mut MaintenanceScope<'_>) -> R,
    ) -> Result<Result<R, ExecutorRefusal>, WorkCeilingDenial> {
        let cancel = worth_execution::CancellationToken::new();
        let work = AdmissibleWork::new(IoLane::BackgroundMaintenance, &cancel);
        if let Err(refusal) = self.admit_maintenance(&work) {
            return Ok(Err(refusal));
        }
        let request = *request;
        let run = |lease: Option<&worth_execution::ExecutionResourceLease<'_>>| {
            request.run_native_with_checkpoint(|context| {
                let interruption = context.retain_interruption_view(lease).ok().map(Arc::new);
                let mut funding = || {
                    if context.has_accounting() {
                        context.checkpoint(1)
                    } else {
                        context.poll()
                    }
                    .map_err(WorkCeilingDenial::Stopped)
                };
                MaintenanceScope::enter(
                    self,
                    work,
                    MaintenanceBudget::unbounded(),
                    Some(&mut funding),
                    interruption,
                )
                .map(|mut scope| pass(&mut scope))
            })
        };
        let stepped = if request.is_leased() {
            request.in_scope(run)
        } else {
            Ok(run(None))
        };
        stepped.and_then(|stepped| stepped).map(|(value, _)| value)
    }

    /// Refuses every later admission; held permits, scopes and settlements
    /// continue.
    pub fn begin_shutdown(&self) {
        self.gate.begin_shutdown();
    }

    /// Waits until no permit, settlement or maintenance scope is held.
    pub fn await_quiescent(&self) {
        self.gate.await_quiescent();
    }

    pub fn active_maintenance(&self) -> usize {
        self.gate.active_maintenance()
    }

    fn admit_maintenance(&self, work: &AdmissibleWork<'_>) -> Result<(), ExecutorRefusal> {
        if work.lane() != IoLane::BackgroundMaintenance {
            return Err(ExecutorRefusal::LaneNotAdmitted);
        }
        if self.gate.is_shutting_down() {
            return Err(ExecutorRefusal::ShuttingDown);
        }
        work.check_before_effects()
    }
}
