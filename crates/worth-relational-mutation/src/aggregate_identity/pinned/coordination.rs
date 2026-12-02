//! One exact-source, original-funded handoff for Native aggregate read audiences.
use super::super::funding::AggregateWork;
use super::*;
use worth_execution::{ChargedBytes, ExecutionMemoryReservation};
use worth_relational_branch::internal_port::branch::root::RelationalBranchRoot;
use worth_relational_storage::internal_port::storage::residency::probe_head;

#[derive(Clone, Copy, Default)]
pub(super) struct Limits<'input> {
    pub(super) maximum_work: Option<u64>,
    pub(super) control: Option<&'input dyn Fn() -> Result<(), Cause>>,
}

pub(super) fn read<Value: ChargedBytes, Output>(
    basis: &VisibilitySnapshotBasis,
    execution: &ExecutionRequest<'_, '_>,
    limits: Limits<'_>,
    build: impl Fn(
        &RelationalBranchRoot,
        &InvariantStateView<'_>,
        &mut AggregateWork<'_, '_, '_, '_>,
    ) -> BuildResult<Value>,
    finish: impl FnOnce(
        Value,
        AggregateReadObservations,
        u64,
        Option<ExecutionMemoryReservation>,
    ) -> Output,
) -> Result<Output, PinnedAggregateReadDenial> {
    let mut reads = AggregateReadObservations::default();
    let mut work = 0u64;
    let mut settled = None;
    let handoff = execution.run_native_with_checkpoint(|context| {
        settled = Some((|| {
            context
                .poll()
                .map_err(|stop| FundingFailure::Execution(stop.into()))?;
            let root = RelationalBranchRootState::new(basis.retain_root());
            // A cold region is an unresolved dependency, even if the
            // provisional traversal can construct an answer from warm rows.
            // Only the answering round's work and reads are reported or limited.
            let (value, retention) = probe_head(execution, &root, |round| {
                (reads, work) = Default::default();
                let view = InvariantStateView::new(round, basis.version_id());
                let mut checkpoint = |units| read_checkpoint(limits, &mut work, units);
                funding::run_read(execution, &mut checkpoint, &mut reads, |funded| {
                    build(root.root(), &view, funded)
                })
            })
            .map_err(|failure| FundingFailure::Execution(failure.into()))??;
            let result = finish(value, reads, work, retention);
            if let Some(control) = limits.control {
                control().map_err(FundingFailure::Execution)?;
            }
            context
                .poll()
                .map_err(|stop| FundingFailure::Execution(stop.into()))?;
            Ok(result)
        })());
    });
    let result = match (handoff, settled) {
        (Ok(((), _)), Some(result)) => result,
        (
            Err(worth_execution::WorkCeilingDenial::Stopped(
                worth_execution::MapKernelStop::NestedStopped,
            )),
            Some(Err(failure)),
        ) => Err(failure),
        (Err(stop), _) => Err(FundingFailure::Execution(stop.into())),
        (Ok(_), None) => unreachable!("successful Native entry invokes its read"),
    };
    result.map_err(|failure| PinnedAggregateReadDenial {
        kind: denial::kind(failure),
        reads,
        work,
    })
}

fn read_checkpoint(limits: Limits<'_>, work: &mut u64, units: u64) -> BuildResult<()> {
    *work = work
        .checked_add(units)
        .ok_or(MapKernelFailure::ResultCapacityExceeded)?;
    if let Some(control) = limits.control {
        control().map_err(|cause| MapKernelFailure::Domain(PlanDenial::Execution(cause)))?;
    }
    if limits.maximum_work.is_some_and(|maximum| *work > maximum) {
        return Err(MapKernelFailure::Domain(PlanDenial::ReadWorkLimitExceeded));
    }
    Ok(())
}
