//! Bounded, cancellable work over one pinned snapshot.
use std::sync::Arc;

use worth_exec::{
    issue_root_work, CancellationSource, ChargedBytes, ExecutionBudget, Work, WorkLedger,
};

use crate::home::Core;
use crate::read::PinnedSnapshot;
use crate::session::Session;
use crate::Error;

/// An owned, cancel-only capability for the caller launching a job.
/// Clones stop the same job, including all its ordered children.
#[derive(Clone)]
pub struct CancelHandle(CancellationSource);

impl CancelHandle {
    pub fn cancel(&self) {
        self.0.cancel();
    }
}

/// A job over one snapshot.
pub struct ManagedComputeJob<P> {
    core: Arc<Core>,
    snapshot: PinnedSnapshot<P>,
    /// The caller's budget narrowed to the home's operator ceiling.
    budget: ExecutionBudget,
    cancel: CancellationSource,
}

/// A running job reads its snapshot under the work budget it owns.
pub struct JobContext<'j, P> {
    snapshot: &'j PinnedSnapshot<P>,
    work: Work,
}

impl<P> Session<P> {
    /// A job over the session's head now, within the caller's budget
    /// narrowed to the home's [`max_job_budget`](crate::HomeConfig::max_job_budget).
    pub fn compute_job(&self, budget: ExecutionBudget) -> Result<ManagedComputeJob<P>, Error> {
        self.core.require_open()?;
        let snapshot = self.pin()?;
        Ok(ManagedComputeJob {
            core: self.core.clone(),
            snapshot,
            budget: budget.narrow(self.core.config.max_job_budget),
            cancel: CancellationSource::new(),
        })
    }
}

impl Core {
    /// The work of one merge review. No caller holds a job to charge it to,
    /// so the home's operator ceiling bounds it as it bounds a job.
    pub(crate) fn review_work(&self) -> Work {
        issue_root_work(
            self.config.engine.worker_policy(),
            self.config.max_job_budget,
            CancellationSource::new().token(),
        )
        .reporting(&self.lowered.settlement.helpers)
    }
}

impl<P> ManagedComputeJob<P> {
    /// Take this handle before launching the job to stop it from any thread.
    pub fn cancellation(&self) -> CancelHandle {
        CancelHandle(self.cancel.clone())
    }

    /// A cancelled or over-budget run refuses even if the callback succeeds.
    pub fn run<R>(
        &self,
        job: impl FnOnce(&mut JobContext<'_, P>) -> Result<R, Error>,
    ) -> Result<(R, WorkLedger), Error> {
        self.core.require_open()?;
        let work = issue_root_work(
            self.core.config.engine.worker_policy(),
            self.budget,
            self.cancel.token(),
        )
        .reporting(&self.core.lowered.settlement.helpers);
        let mut context = JobContext {
            snapshot: &self.snapshot.read_under(&work),
            work,
        };
        let answer = job(&mut context);
        context.check_stop()?;
        Ok((answer?, context.work.ledger()))
    }
}

impl<P> JobContext<'_, P> {
    /// Borrow this run's cancellation token, worker lease and budget together.
    pub fn work(&self) -> &Work {
        &self.work
    }

    /// The snapshot the job reads; it never moves under the job.
    pub fn snapshot(&self) -> &PinnedSnapshot<P> {
        self.snapshot
    }

    /// Fails when the job was cancelled or passed its budget, even if the
    /// refused charge was ignored: either stop ends the job.
    pub fn check_stop(&self) -> Result<(), Error> {
        // Every charge checkpoints first. A ceiling already reached
        // therefore precedes any cancellation observed here.
        if let Some(stop) = self.work.exceeded() {
            return Err(stop.into());
        }
        Ok(self.work.checkpoint()?)
    }

    /// Charges `units` of work and `bytes` of memory to the job's budget.
    pub fn charge(&self, units: u64, bytes: u64) -> Result<(), Error> {
        Ok(self.work.charge(units, ChargedBytes::new(bytes))?)
    }
}
