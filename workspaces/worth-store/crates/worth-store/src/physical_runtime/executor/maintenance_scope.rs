//! The capability every background maintenance pass runs inside.
//!
//! A scope is granted only by [`super::PhysicalExecutor::enter_maintenance`]
//! (or, for a pass funded by an execution request, by the executor's
//! request-bound entry). It holds the executor's maintenance fence, the
//! pass's cancellation and deadline, its step budget and, when funded by a
//! request, the interruption view bound to that request's own lease. A pass
//! cannot forget any of them, because a maintenance helper that takes
//! `&mut MaintenanceScope<'_>` cannot be called without one:
//!
//! ```compile_fail
//! use worth_store::physical_runtime::executor::{MaintenanceBudget, MaintenanceScope};
//! fn reclaim_displaced(scope: &mut MaintenanceScope<'_>) {}
//! let forged = MaintenanceScope { budget: MaintenanceBudget::unbounded(), steps: 0 };
//! ```
//!
//! The lawful twin enters through the executor:
//!
//! ```
//! use std::num::NonZeroUsize;
//! use worth_execution::CancellationToken;
//! use worth_store::physical_runtime::executor::*;
//!
//! fn reclaim_displaced(scope: &mut MaintenanceScope<'_>) -> Result<u64, ExecutorRefusal> {
//!     while scope.check_continue().is_ok() {}
//!     Ok(scope.steps_taken())
//! }
//!
//! let limits = IoPermitGateLimits::new(NonZeroUsize::new(2).unwrap(), NonZeroUsize::MIN);
//! let executor = PhysicalExecutor::new(limits);
//! let cancel = CancellationToken::new();
//! let work = AdmissibleWork::new(IoLane::BackgroundMaintenance, &cancel);
//! let mut scope = executor
//!     .enter_maintenance(work, MaintenanceBudget::steps(3))
//!     .expect("an open executor admits maintenance");
//! assert_eq!(reclaim_displaced(&mut scope), Ok(3));
//! ```
use std::num::NonZeroU64;
use std::sync::Arc;

use worth_execution::{ExecutionInterruptionView, WorkCeilingDenial};

use super::{
    AdmissibleWork, ArtifactId, ExecutorRefusal, MediaFaultError, PhysicalExecutor, PhysicalIoError,
};

/// The step allowance of one maintenance pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MaintenanceBudget {
    max_steps: Option<NonZeroU64>,
}

impl MaintenanceBudget {
    pub const fn steps(max_steps: u64) -> Self {
        Self {
            max_steps: NonZeroU64::new(max_steps),
        }
    }

    pub const fn unbounded() -> Self {
        Self { max_steps: None }
    }
}

/// One maintenance pass's admitted window over the executor.
pub struct MaintenanceScope<'a> {
    executor: &'a PhysicalExecutor,
    work: AdmissibleWork<'a>,
    budget: MaintenanceBudget,
    steps: u64,
    funding: Option<&'a mut dyn FnMut() -> Result<(), WorkCeilingDenial>>,
    interruption: Option<Arc<ExecutionInterruptionView>>,
}

impl<'a> MaintenanceScope<'a> {
    /// Enters the executor's maintenance fence. Only the executor calls it.
    pub(super) fn enter(
        executor: &'a PhysicalExecutor,
        work: AdmissibleWork<'a>,
        budget: MaintenanceBudget,
        funding: Option<&'a mut dyn FnMut() -> Result<(), WorkCeilingDenial>>,
        interruption: Option<Arc<ExecutionInterruptionView>>,
    ) -> Result<Self, ExecutorRefusal> {
        executor.gate().enter_maintenance()?;
        Ok(Self {
            executor,
            work,
            budget,
            steps: 0,
            funding,
            interruption,
        })
    }

    /// A cooperative safe point: refuses the next step for shutdown,
    /// cancellation, an expired deadline or a spent budget.
    pub fn check_continue(&mut self) -> Result<(), ExecutorRefusal> {
        if self.executor.gate().is_shutting_down() {
            return Err(ExecutorRefusal::ShuttingDown);
        }
        self.work.check_before_effects()?;
        if let Some(max) = self.budget.max_steps {
            if self.steps >= max.get() {
                return Err(ExecutorRefusal::BudgetExhausted);
            }
        }
        self.steps += 1;
        Ok(())
    }

    /// Funds one step of a request-funded pass from its request, or reports
    /// the request's stop. A pass without a funding request is always funded.
    pub fn admit(&mut self) -> Result<(), WorkCeilingDenial> {
        self.funding.as_mut().map_or(Ok(()), |funding| funding())
    }

    /// The interruption a maintenance checkpoint observes, when the funding
    /// request's controls could be retained.
    pub fn interruption(&self) -> Option<&Arc<ExecutionInterruptionView>> {
        self.interruption.as_ref()
    }

    pub const fn steps_taken(&self) -> u64 {
        self.steps
    }

    pub const fn work(&self) -> &AdmissibleWork<'a> {
        &self.work
    }

    /// Reads `artifact` under the scope's background admission.
    pub fn read<T>(
        &mut self,
        artifact: ArtifactId,
        read: impl FnOnce() -> Result<T, MediaFaultError>,
    ) -> Result<T, PhysicalIoError> {
        self.executor.read_at(&self.work, artifact, read)
    }

    /// Overwrites, truncates or reclaims `artifact` exclusively.
    pub fn overwrite<T>(
        &mut self,
        artifact: ArtifactId,
        write: impl FnOnce() -> Result<T, MediaFaultError>,
    ) -> Result<T, PhysicalIoError> {
        self.executor.overwrite_at(&self.work, artifact, write)
    }
}

impl Drop for MaintenanceScope<'_> {
    fn drop(&mut self) {
        self.executor.gate().leave_maintenance();
    }
}
