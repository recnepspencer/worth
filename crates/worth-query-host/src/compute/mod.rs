//! Bounded, cancellable work over one pinned snapshot.
use std::sync::Arc;

use worth_exec::{
    issue_root_work, CancellationSource, CancellationToken, ChargedBytes, ExecutionBudget,
    ExecutionRequestPolicy, Work, WorkLedger,
};

use crate::home::Core;
use crate::read::PinnedSnapshot;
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

/// A running job reads its snapshot under the work budget it owns.
pub struct JobContext<'j, P> {
    snapshot: &'j PinnedSnapshot<P>,
    work: &'j Work,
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
    check_stop(&work)?;
    Ok((answer?, work.ledger()))
}

fn check_stop(work: &Work) -> Result<(), Error> {
    // Every charge checkpoints first. A ceiling already reached
    // therefore precedes any cancellation observed here.
    if let Some(stop) = work.exceeded() {
        return Err(stop.into());
    }
    Ok(work.checkpoint()?)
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
        self.config
            .engine
            .worker_pool()
            .issue_root_work(
                self.config.execution.merge_reviews,
                CancellationSource::new().token(),
            )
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
        let work = self
            .core
            .config
            .engine
            .worker_pool()
            .issue_root_work(self.budget, self.stop.clone())
            .reporting(&self.core.lowered.settlement.helpers);
        work.run_admitted(|| {
            self.core.require_open()?;
            let mut context = JobContext {
                snapshot: &self.snapshot.read_under(&work),
                work: &work,
            };
            let answer = job(&mut context);
            context.check_stop()?;
            Ok((answer?, work.ledger()))
        })
    }
}

impl<P> JobContext<'_, P> {
    /// Borrow this run's cancellation token, worker lease and budget together.
    pub fn work(&self) -> &Work {
        self.work
    }

    /// The snapshot the job reads; it never moves under the job.
    pub fn snapshot(&self) -> &PinnedSnapshot<P> {
        self.snapshot
    }

    /// Fails when the job was cancelled or passed its budget, even if the
    /// refused charge was ignored: either stop ends the job.
    pub fn check_stop(&self) -> Result<(), Error> {
        check_stop(self.work)
    }

    /// Charges `units` of work and `bytes` of memory to the job's budget.
    pub fn charge(&self, units: u64, bytes: u64) -> Result<(), Error> {
        Ok(self.work.charge(units, ChargedBytes::new(bytes))?)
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
        check_stop(&work)?;
        answer
    }
}
