//! Managed compute jobs, job contexts, and persistent memo writers over
//! pinned and preview snapshots.

use std::marker::PhantomData;
use std::sync::{Arc, Weak};

use worth_exec::{
    CancellationSource, CancellationToken, ChargedBytes, ExecutionBudget, Work, WorkLedger,
};
use worth_query_decl::lowering::{
    Contains, Declares, Entity, Fold, FoldSubject, Producer, ReaderFold, Reduced, WorthAnswer,
    WorthFold, WorthPart, WorthRecipe,
};
use worth_query_decl::{Answer, EntityRef};
use worth_query_host::{Error, PinnedSnapshot, PreviewSnapshot};
use worth_query_runtime::{Core, RuntimeComputeOps};

/// A bounded, cancellable compute job bound to one [`PinnedSnapshot`].
pub struct ManagedComputeJob<P> {
    core: Arc<Core>,
    snapshot: PinnedSnapshot<P>,
    budget: ExecutionBudget,
    stop: CancellationToken,
}

impl<P> ManagedComputeJob<P> {
    pub fn on_preview<R>(
        preview: &PreviewSnapshot<'_, P>,
        run: impl FnOnce(&JobContext<'_, P, PreviewSnapshot<'_, P>>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let core = preview.runtime_core_ref()?;
        core.require_open()?;
        let work = core.issue_work(
            core.execution_profile().managed_jobs,
            CancellationSource::new().token(),
        );
        work.run_admitted(|| {
            core.require_open()?;
            let ctx = JobContext::new(preview, &work);
            let value = run(&ctx)?;
            work.require_running()?;
            Ok(value)
        })
    }

    pub(crate) fn open(
        snapshot: &PinnedSnapshot<P>,
        budget: ExecutionBudget,
        stop: CancellationToken,
    ) -> Result<Self, Error> {
        let core = snapshot.runtime_core_ref()?;
        core.require_open()?;
        Ok(Self {
            budget: budget.narrow(core.execution_profile().managed_jobs),
            core,
            snapshot: snapshot.clone(),
            stop,
        })
    }

    /// A cancelled or over-budget run refuses even if the callback succeeds.
    pub fn run<R>(
        &self,
        job: impl FnOnce(&mut JobContext<'_, P>) -> Result<R, Error>,
    ) -> Result<(R, WorkLedger), Error> {
        self.core.require_open()?;
        let work = self.core.issue_work(self.budget, self.stop.clone());
        work.run_admitted(|| {
            self.core.require_open()?;
            let mut context = JobContext {
                snapshot: &self.snapshot,
                work: &work,
                program: PhantomData,
            };
            let answer = job(&mut context);
            context.check_stop()?;
            Ok((answer?, work.ledger()))
        })
    }
}

/// Execution context for one running managed compute job over snapshot `S`.
pub struct JobContext<'j, P, S = PinnedSnapshot<P>> {
    snapshot: &'j S,
    work: &'j Work,
    program: PhantomData<fn() -> P>,
}

impl<'j, P, S> JobContext<'j, P, S> {
    pub(crate) fn new(snapshot: &'j S, work: &'j Work) -> Self {
        Self {
            snapshot,
            work,
            program: PhantomData,
        }
    }

    pub fn work(&self) -> &Work {
        self.work
    }

    pub fn snapshot(&self) -> &S {
        self.snapshot
    }

    pub fn check_stop(&self) -> Result<(), Error> {
        Ok(self.work.require_running()?)
    }

    pub fn charge(&self, units: u64, bytes: u64) -> Result<(), Error> {
        Ok(self.work.charge(units, ChargedBytes::new(bytes))?)
    }
}

impl<P, S: RuntimeComputeOps<P>> JobContext<'_, P, S> {
    pub fn ask<W: WorthRecipe>(
        &self,
        question: &W::Question,
    ) -> Result<Answer<W::Output, W::Refusal>, Error>
    where
        P: Declares<Producer, W>,
    {
        self.snapshot.runtime_ask::<W>(self.work, question)
    }

    pub fn ask_each<W: WorthRecipe>(
        &self,
        questions: &[W::Question],
    ) -> Result<Vec<Answer<W::Output, W::Refusal>>, Error>
    where
        P: Declares<Producer, W>,
    {
        self.snapshot.runtime_ask_each::<W>(self.work, questions)
    }

    pub fn fold<F: WorthFold<Audience = ReaderFold>>(
        &self,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<Reduced<F::Summary>, Error>
    where
        P: Declares<Fold, F>,
    {
        self.snapshot.runtime_fold::<F>(self.work, root)
    }

    pub fn standing<A: WorthAnswer>(
        &self,
        row: EntityRef<A>,
    ) -> Result<Option<S::Standing<A>>, Error>
    where
        P: Declares<Entity, A> + Declares<Producer, A::Question>,
    {
        self.snapshot.runtime_standing::<A>(self.work, row)
    }
}

/// The home operator's leave to persist memo readings on one home, and nothing else.
pub struct MemoWriter<P> {
    core: Weak<Core>,
    program: PhantomData<fn(P) -> P>,
}

impl<P> Clone for MemoWriter<P> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            core: self.core.clone(),
            program: PhantomData,
        }
    }
}

impl<P> MemoWriter<P> {
    pub(crate) fn from_core(core: &Arc<Core>) -> Self {
        Self {
            core: Arc::downgrade(core),
            program: PhantomData,
        }
    }

    #[inline]
    pub fn part<M: WorthPart>(&self) -> MemoWriter<M>
    where
        P: Contains<M>,
    {
        MemoWriter {
            core: self.core.clone(),
            program: PhantomData,
        }
    }

    pub fn persist_answer<W: WorthRecipe>(
        &self,
        job: &JobContext<'_, P>,
        question: &W::Question,
    ) -> Result<Answer<W::Output, W::Refusal>, Error>
    where
        P: Declares<Producer, W>,
    {
        let core = self
            .core
            .upgrade()
            .ok_or_else(|| Error::from(worth_relational::Error::HomeClosed))?;
        job.snapshot
            .runtime_persist_ask::<W>(&core, job.work, question)
    }

    pub fn persist_fold<F: WorthFold<Audience = ReaderFold>>(
        &self,
        job: &JobContext<'_, P>,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<Reduced<F::Summary>, Error>
    where
        P: Declares<Fold, F>,
    {
        let core = self
            .core
            .upgrade()
            .ok_or_else(|| Error::from(worth_relational::Error::HomeClosed))?;
        job.snapshot
            .runtime_persist_fold::<F>(&core, job.work, root)
    }
}

/// Preview-snapshot compute-job extension.
// v2-guard: law-trait
pub trait OpsPreviewExt<P> {
    fn with_job<R>(
        &self,
        job: impl FnOnce(&JobContext<'_, P, Self>) -> Result<R, Error>,
    ) -> Result<R, Error>
    where
        Self: Sized;
}

impl<P> OpsPreviewExt<P> for PreviewSnapshot<'_, P> {
    fn with_job<R>(
        &self,
        job: impl FnOnce(&JobContext<'_, P, Self>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let core = self.runtime_core_ref()?;
        core.require_open()?;
        let budget = core.execution_profile().managed_jobs;
        let work = core.issue_work(budget, CancellationSource::new().token());
        work.run_admitted(|| {
            let context = JobContext::new(self, &work);
            let answer = job(&context);
            context.check_stop()?;
            answer
        })
    }
}
