//! Maintenance passes funded by a caller's execution request.
//!
//! Every request-funded pass (sealed-page repack, arena evacuation, reclaim
//! and the maintenance checkpoints they complete) runs inside a
//! [`MaintenanceScope`] the instance executor grants, so shutdown fences it
//! and quiescence waits for it. The executor binds the scope's interruption
//! view to the request's own lease: inside a leased run, naming no lease is an
//! unrelated-lease request stop that latches the run and refuses every later
//! step, so a leased caller (the Home maintenance worker, a leased close)
//! lends its lease, and a serial caller has none.
use worth_execution::{ExecutionRequest, WorkCeilingDenial};

use super::ServingPhysicalRuntime;
use crate::physical_runtime::executor::{ExecutorRefusal, MaintenanceScope};

impl ServingPhysicalRuntime {
    pub(in crate::physical_runtime) fn run_maintenance<R>(
        &self,
        request: &ExecutionRequest<'_, '_>,
        pass: impl FnOnce(&mut MaintenanceScope<'_>) -> R,
    ) -> Result<Result<R, ExecutorRefusal>, WorkCeilingDenial> {
        let Ok(parts) = self.admit_parts() else {
            return Ok(Err(ExecutorRefusal::ShuttingDown));
        };
        parts
            .dispatch_admission
            .executor()
            .run_maintenance_within_request(request, pass)
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use worth_execution::{
        CancellationSource, ExecutionRequest, ExecutionResourceLease, LeaseRequest,
    };
    use worth_foundational::{
        DeterminismContract, ExecutionBudget, ExecutionPosture, ExecutionRequestPolicy,
    };

    use crate::physical_runtime::executor::{IoPermitGateLimits, PhysicalExecutor};

    /// The Home maintenance worker's shape: a controlled child request inside
    /// the root lease's native run. A pass whose scope binds its own lease
    /// keeps the request live; naming no lease stops the request for good.
    #[test]
    fn a_leased_pass_inside_an_outer_native_run_binds_its_interruption_view_to_its_own_lease() {
        let executor = PhysicalExecutor::new(IoPermitGateLimits::new(
            NonZeroUsize::new(2).unwrap(),
            NonZeroUsize::MIN,
        ));
        let root = ExecutionResourceLease::serial(LeaseRequest {
            policy: ExecutionRequestPolicy::new(
                ExecutionPosture::Serial,
                DeterminismContract::CanonicalBitwise,
                ExecutionBudget::new(NonZeroUsize::MIN, Some(64 << 20), Some(1 << 20)),
            ),
            deadline: None,
            cancellation: CancellationSource::new().token(),
        })
        .unwrap();
        let outer = ExecutionRequest::leased(&root).run_native(|_| {
            let child = root.controlled_child(CancellationSource::new().token(), None);
            let request = ExecutionRequest::leased(&child);
            let bound = executor
                .run_maintenance_within_request(&request, |scope| {
                    scope.admit().map(|()| scope.interruption().is_some())
                })
                .expect("a pass bound to its own lease runs")
                .expect("an open executor admits the pass");
            assert_eq!(bound, Ok(true), "its interruption view is admitted");
            assert_eq!(executor.active_maintenance(), 0, "the scope closed");
            let next = request
                .run_native_with_checkpoint(|context| context.checkpoint(1))
                .expect("the request stays live for the next pass");
            assert!(next.0.is_ok());
            let unbound = request.run_native_with_checkpoint(|context| {
                context.retain_interruption_view(None).map(drop)
            });
            assert!(
                !matches!(unbound, Ok((Ok(()), _))),
                "naming no lease inside a leased run is refused"
            );
        });
        // That refusal is a request stop: the whole outer run reports it.
        assert!(matches!(
            outer,
            Err(worth_execution::WorkCeilingDenial::Stopped(_))
        ));
    }
}
