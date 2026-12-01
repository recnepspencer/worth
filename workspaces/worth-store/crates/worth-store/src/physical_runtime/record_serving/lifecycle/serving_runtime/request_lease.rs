//! The lease a maintenance pass binds its interruption view to.
//!
//! An interruption view inside a leased run must name that run's own lease:
//! naming none is an unrelated-lease request stop, which latches the run and
//! refuses every later step of it. A leased caller (the Home maintenance
//! worker, a leased close) therefore lends its lease through `in_scope`, as
//! Application's checkpoint journey does; a serial caller has no lease.
use worth_execution::{ExecutionRequest, ExecutionResourceLease, WorkCeilingDenial};

pub(super) fn with_request_lease<R>(
    request: &ExecutionRequest<'_, '_>,
    run: impl for<'scope> FnOnce(Option<&'scope ExecutionResourceLease<'_>>) -> R,
) -> Result<R, WorkCeilingDenial> {
    if request.is_leased() {
        request.in_scope(run)
    } else {
        Ok(run(None))
    }
}

#[cfg(test)]
mod tests {
    use super::with_request_lease;
    use worth_execution::{
        CancellationSource, ExecutionRequest, ExecutionResourceLease, LeaseRequest,
    };
    use worth_foundational::{
        DeterminismContract, ExecutionBudget, ExecutionPosture, ExecutionRequestPolicy,
    };

    /// The Home maintenance worker's shape: a controlled child request inside
    /// the root lease's native run. A pass that binds its own lease keeps the
    /// request live; naming no lease stops the request for good.
    #[test]
    fn a_leased_pass_inside_an_outer_native_run_binds_its_interruption_view_to_its_own_lease() {
        let root = ExecutionResourceLease::serial(LeaseRequest {
            policy: ExecutionRequestPolicy::new(
                ExecutionPosture::Serial,
                DeterminismContract::CanonicalBitwise,
                ExecutionBudget::new(std::num::NonZeroUsize::MIN, Some(64 << 20), Some(1 << 20)),
            ),
            deadline: None,
            cancellation: CancellationSource::new().token(),
        })
        .unwrap();
        let outer = ExecutionRequest::leased(&root).run_native(|_| {
            let child = root.controlled_child(CancellationSource::new().token(), None);
            let request = ExecutionRequest::leased(&child);
            let bound = with_request_lease(&request, |lease| {
                request.run_native_with_checkpoint(|context| {
                    context.retain_interruption_view(lease).map(drop)
                })
            })
            .unwrap()
            .expect("a pass bound to its own lease runs");
            assert!(bound.0.is_ok(), "its interruption view is admitted");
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
