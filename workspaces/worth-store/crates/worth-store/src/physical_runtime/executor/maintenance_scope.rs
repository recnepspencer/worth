//! The capability every background maintenance pass runs inside.
//!
//! A scope is granted only by [`super::PhysicalExecutor::run_maintenance`]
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
//! Every funded step ([`MaintenanceScope::admit`]) first passes the
//! executor's safe point ([`MaintenanceScope::check_continue`]); once a step
//! is refused the executor refuses the whole pass. The lawful twin enters
//! through the executor:
//!
//! ```
//! use std::num::NonZeroUsize;
//! use worth_store::physical_runtime::executor::*;
//!
//! fn reclaim_displaced(scope: &mut MaintenanceScope<'_>) -> u64 {
//!     let mut steps = 0;
//!     while scope.admit().is_ok() {
//!         steps += 1;
//!     }
//!     steps
//! }
//!
//! let limits = IoPermitGateLimits::new(NonZeroUsize::new(2).unwrap(), NonZeroUsize::MIN);
//! let executor = PhysicalExecutor::new(limits);
//! let work = AdmissibleWork::shutdown_bound(IoLane::BackgroundMaintenance);
//! let refused = executor.run_maintenance(work, MaintenanceBudget::steps(3), reclaim_displaced);
//! // Three steps ran; the fourth spent the budget, which refuses the pass.
//! assert_eq!(refused, Err(ExecutorRefusal::BudgetExhausted));
//! executor.begin_shutdown();
//! let fenced = executor.run_maintenance(work, MaintenanceBudget::unbounded(), reclaim_displaced);
//! assert_eq!(fenced, Err(ExecutorRefusal::ShuttingDown));
//! ```
use std::sync::Arc;

use worth_execution::{ExecutionInterruptionView, MapKernelStop, WorkCeilingDenial};

use super::{AdmissibleWork, ExecutorRefusal, PhysicalExecutor};

/// The step allowance of one maintenance pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MaintenanceBudget {
    max_steps: Option<u64>,
}

impl MaintenanceBudget {
    pub const fn steps(max_steps: u64) -> Self {
        Self {
            max_steps: Some(max_steps),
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
    refused: Option<ExecutorRefusal>,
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
            refused: None,
        })
    }

    /// Runs `pass` in this scope; a refused step refuses the pass.
    pub(super) fn run<R>(
        mut self,
        pass: impl FnOnce(&mut Self) -> R,
    ) -> Result<R, ExecutorRefusal> {
        let value = pass(&mut self);
        self.refused.map_or(Ok(value), Err)
    }

    /// A cooperative safe point: refuses the next step for shutdown,
    /// cancellation, an expired deadline or a spent budget. A refusal is
    /// latched, so the executor refuses the pass that observed it.
    pub fn check_continue(&mut self) -> Result<(), ExecutorRefusal> {
        if let Some(refusal) = self.refused {
            return Err(refusal);
        }
        let refusal = if self.executor.gate().is_shutting_down() {
            Err(ExecutorRefusal::ShuttingDown)
        } else {
            self.work.check_before_effects()
        };
        let refusal = refusal.and_then(|()| match self.budget.max_steps {
            Some(max) if self.steps >= max => Err(ExecutorRefusal::BudgetExhausted),
            _ => Ok(()),
        });
        if let Err(refusal) = refusal {
            self.refused = Some(refusal);
            return Err(refusal);
        }
        self.steps += 1;
        Ok(())
    }

    /// One step of the pass: the executor's safe point, then funding from
    /// the pass's request, or that request's stop. A pass without a funding
    /// request is funded whenever the executor lets it continue. A refused
    /// safe point ends the pass as a stop the executor then reports as the
    /// latched refusal, so the stop never leaves the scope.
    pub fn admit(&mut self) -> Result<(), WorkCeilingDenial> {
        if self.check_continue().is_err() {
            return Err(WorkCeilingDenial::Stopped(MapKernelStop::Cancelled));
        }
        self.funding.as_mut().map_or(Ok(()), |funding| funding())
    }

    /// The interruption a maintenance checkpoint observes, when the funding
    /// request's controls could be retained.
    pub fn interruption(&self) -> Option<&Arc<ExecutionInterruptionView>> {
        self.interruption.as_ref()
    }
}

impl Drop for MaintenanceScope<'_> {
    fn drop(&mut self) {
        self.executor.gate().leave_maintenance();
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use crate::physical_runtime::executor::{
        AdmissibleWork, ExecutorRefusal, IoLane, IoPermitGateLimits, MaintenanceBudget,
        PhysicalExecutor,
    };

    #[test]
    fn zero_step_budget_refuses_before_running_any_step() {
        let limits = IoPermitGateLimits::new(NonZeroUsize::MIN, NonZeroUsize::MIN);
        let executor = PhysicalExecutor::new(limits);
        let work = AdmissibleWork::shutdown_bound(IoLane::BackgroundMaintenance);
        let mut steps = 0_u64;

        let outcome = executor.run_maintenance(work, MaintenanceBudget::steps(0), |scope| {
            while scope.admit().is_ok() {
                steps += 1;
            }
        });

        assert_eq!(outcome, Err(ExecutorRefusal::BudgetExhausted));
        assert_eq!(steps, 0);
    }
}
