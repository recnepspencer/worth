//! Bounded, cancellable work over one pinned snapshot.
use std::sync::Arc;

use worth_exec::{CancellationSource, CancellationToken, ExecutionBudget, WorkLedger};

use crate::home::Core;
use crate::read::{JobContext, PinnedSnapshot, PreviewSnapshot};
use crate::session::Session;
use crate::Error;

/// A job over one snapshot.
pub struct ManagedComputeJob<P> {
    core: Arc<Core>,
    snapshot: PinnedSnapshot<P>,
    /// The caller's budget narrowed to the home's operator ceiling.
    budget: ExecutionBudget,
    stop: CancellationToken,
}

impl<P> Session<P> {
    /// A job over the session's head now, within the caller's budget
    /// narrowed to the home's [`managed_jobs`](crate::ExecutionProfile::managed_jobs).
    #[inline]
    pub fn compute_job(
        &self,
        budget: ExecutionBudget,
        stop: CancellationToken,
    ) -> Result<ManagedComputeJob<P>, Error> {
        self.pin()?.compute_job(budget, stop)
    }
}

impl<P> PinnedSnapshot<P> {
    /// Run on the commit already held, under the asker's cancellation token.
    #[inline]
    pub fn compute_job(
        &self,
        budget: ExecutionBudget,
        stop: CancellationToken,
    ) -> Result<ManagedComputeJob<P>, Error> {
        let core = &self.pinned()?.core;
        core.require_open()?;
        Ok(ManagedComputeJob {
            core: core.clone(),
            snapshot: self.clone(),
            budget: budget.narrow(core.execution_profile().managed_jobs),
            stop,
        })
    }
}

impl<P> ManagedComputeJob<P> {
    /// A cancelled or over-budget run refuses even if the callback succeeds.
    pub fn run<R>(
        &self,
        job: impl FnOnce(&mut JobContext<'_, P>) -> Result<R, Error>,
    ) -> Result<(R, WorkLedger), Error> {
        self.core.require_open()?;
        let work = self.core.issue_work(self.budget, self.stop.clone());
        work.run_admitted(|| {
            self.core.require_open()?;
            let mut context = JobContext::new(&self.snapshot.inner, &self.snapshot, &work);
            let answer = job(&mut context);
            context.check_stop()?;
            Ok((answer?, work.ledger()))
        })
    }
}

impl<P> PinnedSnapshot<P> {
    /// Run one job under the home's managed-job ceiling.
    pub fn with_job<R>(
        &self,
        run: impl FnOnce(&JobContext<'_, P>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let budget = self.inner.pinned()?.core.execution_profile().managed_jobs;
        let job = self.compute_job(budget, CancellationSource::new().token())?;
        Ok(job.run(|job| run(job))?.0)
    }
}

impl<P> PreviewSnapshot<'_, P> {
    /// Runs `job` on this head, for as long as it is lent, within the home's
    /// [`managed_jobs`](crate::ExecutionProfile::managed_jobs). A job over that
    /// budget refuses even if it answers.
    pub fn with_job<R>(
        &self,
        job: impl FnOnce(&JobContext<'_, P, Self>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let core = &self.settled.pinned()?.core;
        core.require_open()?;
        let budget = core.execution_profile().managed_jobs;
        let work = core.issue_work(budget, CancellationSource::new().token());
        work.run_admitted(|| {
            let context = JobContext::new(self.settled, self, &work);
            let answer = job(&context);
            context.check_stop()?;
            answer
        })
    }
}
