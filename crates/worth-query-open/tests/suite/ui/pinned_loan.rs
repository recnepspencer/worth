use worth_query_host::{CancellationToken, Error, ExecutionBudget, PinnedSnapshot, WorkLedger};
use worth_query_ops::{Loan, MeterReading, PinnedSnapshotOpsExt};

fn solve<P>(
    shown: &PinnedSnapshot<P>,
    budget: ExecutionBudget,
    stop: CancellationToken,
    adapter: impl Fn(&Loan<'_>, u64) -> (MeterReading, Result<u64, String>) + Sync,
) -> Result<(Vec<Result<u64, String>>, WorkLedger), Error> {
    shown.compute_job(budget, stop)?.run(|ctx| {
        let _commit = ctx.snapshot().commit();
        Ok(ctx.work().map_ordered(&[1, 2], |lane, &frame| {
            lane.lend(|loan| adapter(loan, frame))
        })?)
    })
}

fn main() {}
