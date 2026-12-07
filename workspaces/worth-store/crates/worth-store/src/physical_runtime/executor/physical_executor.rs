//! The executor that runs every physical effect on its caller's thread.
//!
//! An effect reaches media only inside an [`AdmittedEffect`]: a fair permit
//! from the gate, then a lock on every artifact the effect names. The only
//! lawful way to obtain a [`CommittedSettlement`] is to cross a commit point
//! with one:
//!
//! ```
//! use std::num::NonZeroUsize;
//! use worth_store::physical_runtime::executor::*;
//!
//! let limits = IoPermitGateLimits::new(NonZeroUsize::new(2).unwrap(), NonZeroUsize::MIN);
//! let executor = PhysicalExecutor::new(limits);
//! let barrier = AdmissibleWork::shutdown_bound(IoLane::ForegroundCommit);
//! let wal = [(ArtifactId::new(7), ArtifactAccess::Shared)];
//! let admitted = executor.admit_effect(&barrier, &wal).expect("an open executor admits");
//! // ... the WAL durability barrier runs here, under the permit and lock ...
//! let settlement = admitted.cross_commit_point();
//! executor.begin_shutdown();
//! // Shutdown refuses new work but never committed settlement.
//! assert!(executor.admit_effect(&barrier, &wal).is_err());
//! let settling = executor.gate().acquire_settlement_priority(&settlement);
//! drop(settling);
//! settlement.complete();
//! executor.await_quiescent();
//! ```
//!
//! Forging one, or minting it outside the executor, does not compile:
//!
//! ```compile_fail
//! use worth_store::physical_runtime::executor::CommittedSettlement;
//! let forged = CommittedSettlement::mint();
//! ```
use std::sync::Arc;

use worth_execution::{ExecutionRequest, WorkCeilingDenial};

use super::{
    AdmissibleWork, ArtifactAccess, ArtifactId, ArtifactLockGuard, ArtifactSyncLock,
    CommittedSettlement, ExecutorRefusal, IoLane, IoPermit, IoPermitGate, IoPermitGateLimits,
    MaintenanceBudget, MaintenanceScope,
};

pub struct PhysicalExecutor {
    gate: IoPermitGate,
    locks: ArtifactSyncLock,
}

/// One admitted refusable effect. Its artifact locks release before its
/// permit when it drops.
#[must_use = "dropping an AdmittedEffect releases its permit and locks at once"]
pub struct AdmittedEffect {
    _locks: Vec<ArtifactLockGuard>,
    _permit: IoPermit,
}

impl PhysicalExecutor {
    pub fn new(limits: IoPermitGateLimits) -> Self {
        Self {
            gate: IoPermitGate::new(limits),
            locks: ArtifactSyncLock::new(),
        }
    }

    pub const fn gate(&self) -> &IoPermitGate {
        &self.gate
    }

    /// Admits one refusable effect: a fair permit in `work`'s lane, then a
    /// lock on each of `artifacts` in ascending identity order. Refusal is
    /// possible only here, before the effect; the effect runs while the
    /// returned value is held.
    pub fn admit_effect(
        &self,
        work: &AdmissibleWork<'_>,
        artifacts: &[(ArtifactId, ArtifactAccess)],
    ) -> Result<AdmittedEffect, ExecutorRefusal> {
        let permit = self.gate.acquire(work)?;
        let locks = self.locks.lock_all(&permit, artifacts);
        Ok(AdmittedEffect {
            _locks: locks,
            _permit: permit,
        })
    }

    /// Runs `pass` inside a maintenance scope over the executor, refusing
    /// before any step when the executor is shutting down or `work` is
    /// cancelled, and refusing the pass once any of its steps was refused.
    pub fn run_maintenance<R>(
        &self,
        work: AdmissibleWork<'_>,
        budget: MaintenanceBudget,
        pass: impl FnOnce(&mut MaintenanceScope<'_>) -> R,
    ) -> Result<R, ExecutorRefusal> {
        self.admit_maintenance(&work)?;
        MaintenanceScope::enter(self, work, budget, None, None)?.run(pass)
    }

    /// Runs `pass` inside `request`'s native run, its scope bound to the
    /// request's own lease. A leased caller lends its effective lease; a
    /// serial caller has none. The request's stop is observed at every funded
    /// step, so the scope's work needs no token of its own.
    pub fn run_maintenance_within_request<R>(
        &self,
        request: &ExecutionRequest<'_, '_>,
        pass: impl FnOnce(&mut MaintenanceScope<'_>) -> R,
    ) -> Result<Result<R, ExecutorRefusal>, WorkCeilingDenial> {
        let work = AdmissibleWork::shutdown_bound(IoLane::BackgroundMaintenance);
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
                .and_then(|scope| scope.run(pass))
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

    #[cfg(test)]
    pub(crate) fn active_maintenance(&self) -> usize {
        self.gate.active_maintenance()
    }

    #[cfg(test)]
    pub(super) const fn locks(&self) -> &ArtifactSyncLock {
        &self.locks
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

impl AdmittedEffect {
    /// Releases this effect once the effect it guarded linearized a commit
    /// (a WAL durability barrier), and mints the settlement that commit owes.
    /// Call it only after that effect succeeded: a refused or failed effect
    /// crossed nothing.
    pub fn cross_commit_point(self) -> CommittedSettlement {
        drop(self);
        CommittedSettlement::mint()
    }
}
