//! Bounded, cancellable work over one pinned snapshot.
use std::sync::Arc;

use worth_exec::{
    issue_root_work, CancellationSource, CancellationToken, ExecutionBudget,
    ExecutionRequestPolicy, Work, WorkLedger,
};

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
    /// narrowed to the home's [`max_job_budget`](crate::HomeConfig::max_job_budget).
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
            budget: budget.narrow(core.config.execution.managed_jobs),
            stop,
        })
    }
}

/// Bounded ordered work without a home, reader or snapshot.
pub fn detached_compute<R>(
    policy: ExecutionRequestPolicy,
    budget: ExecutionBudget,
    stop: CancellationToken,
    run: impl FnOnce(&Work) -> Result<R, Error>,
) -> Result<(R, WorkLedger), Error> {
    let work = issue_root_work(policy, budget, stop);
    let answer = run(&work);
    work.require_running()?;
    Ok((answer?, work.ledger()))
}

impl Core {
    pub(crate) fn admission_work(&self) -> Work {
        self.config
            .engine
            .worker_pool()
            .issue_root_work(
                self.config.execution.managed_jobs,
                CancellationSource::new().token(),
            )
            .reporting(&self.lowered.settlement.helpers)
    }

    /// The work of one merge review. No caller holds a job to charge it to,
    /// so the home's merge review ceiling bounds it.
    pub(crate) fn review_work(&self) -> Work {
        self.issue_work(
            self.config.execution.merge_reviews,
            CancellationSource::new().token(),
        )
    }

    fn issue_work(&self, budget: ExecutionBudget, stop: CancellationToken) -> Work {
        (self.config.engine.worker_pool())
            .issue_root_work(budget, stop)
            .reporting(&self.lowered.settlement.helpers)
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

impl<P> PreviewSnapshot<'_, P> {
    /// Runs `job` on this head, for as long as it is lent, within the home's
    /// [`max_job_budget`](crate::HomeConfig::max_job_budget). A job over that
    /// budget refuses even if it answers.
    pub fn with_job<R>(
        &self,
        job: impl FnOnce(&JobContext<'_, P, Self>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let core = &self.settled.pinned()?.core;
        core.require_open()?;
        let budget = core.config.execution.managed_jobs;
        let work = core.issue_work(budget, CancellationSource::new().token());
        work.run_admitted(|| {
            let context = JobContext::new(self.settled, self, &work);
            let answer = job(&context);
            context.check_stop()?;
            answer
        })
    }
}
impl<P> JobContext<'_, P> {
    /// Charge every recipe entered to this job, including nested questions.
    pub fn ask<W: worth_query_decl::WorthRecipe>(
        &self,
        question: W::Question,
    ) -> Result<worth_query_decl::Answer<W::Output, W::Rejection>, Error>
    where
        P: worth_query_decl::Declares<worth_query_decl::Producer, W>,
    {
        self.snapshot().ask_under::<W>(question, self.work())
    }
}

impl<P: worth_query_decl::WorthProgram, A> crate::Draft<'_, P, A> {
    /// Run structural admission under the home's managed job ceiling.
    /// A swallowed stop still outranks the checker result.
    pub fn check_admission<E: From<Error>>(
        &self,
        check: impl FnOnce(&crate::Work) -> Result<(), E>,
    ) -> Result<(), E> {
        let work = self.admission_work();
        let answer = check(&work);
        work.require_running().map_err(Error::from)?;
        answer
    }
}
