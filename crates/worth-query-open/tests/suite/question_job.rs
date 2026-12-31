//! One question as one request: a job of its own, held only to the home's
//! ceiling and never cancelled. A test of budgets or stops runs its own job.
use worth_query_decl::lowering::{Declares, NoRefusal, Producer, WorthRecipe};
use worth_query_decl::Answer;
use worth_query_host::{Error, ExecutionBudget, Home, PinnedSnapshot, PreviewSnapshot};
use worth_query_ops::{
    CancellationSource, JobContext, MemoWriter, OpsHome, OpsPreviewExt, PinnedSnapshotOpsExt,
};

pub fn answered<T>(answer: Answer<T, NoRefusal>) -> T {
    let Answer::Answered(value) = answer;
    value
}

const ALL: std::num::NonZeroU64 = std::num::NonZeroU64::MAX;

/// `ask` in a job of its own on `pin`.
pub fn on_pin<P, T>(
    pin: &PinnedSnapshot<P>,
    ask: impl FnOnce(&JobContext<'_, P>) -> Result<T, Error>,
) -> Result<T, Error> {
    let stop = CancellationSource::new().token();
    let job = pin.compute_job(ExecutionBudget::bounded(ALL, ALL), stop)?;
    Ok(job.run(|job| ask(job))?.0)
}

/// One question on a snapshot.
pub trait AskOnce<P> {
    fn demand<W: WorthRecipe>(
        &self,
        question: &W::Question,
    ) -> Result<Answer<W::Output, W::Refusal>, Error>
    where
        P: Declares<Producer, W>;

    /// The same for a recipe that never declines.
    fn once<W: WorthRecipe<Refusal = NoRefusal>>(
        &self,
        question: impl Into<W::Question>,
    ) -> Result<W::Output, Error>
    where
        P: Declares<Producer, W>,
    {
        Ok(answered(self.demand::<W>(&question.into())?))
    }
}

impl<P> AskOnce<P> for PinnedSnapshot<P> {
    fn demand<W: WorthRecipe>(
        &self,
        question: &W::Question,
    ) -> Result<Answer<W::Output, W::Refusal>, Error>
    where
        P: Declares<Producer, W>,
    {
        self.with_job(|job| job.ask::<W>(question))
    }
}

impl<P> AskOnce<P> for PreviewSnapshot<'_, P> {
    fn demand<W: WorthRecipe>(
        &self,
        question: &W::Question,
    ) -> Result<Answer<W::Output, W::Refusal>, Error>
    where
        P: Declares<Producer, W>,
    {
        self.with_job(|job| job.ask::<W>(question))
    }
}

/// One question whose answer is saved.
pub trait SaveOnce<P> {
    fn persist<W: WorthRecipe>(
        &self,
        pin: &PinnedSnapshot<P>,
        question: &W::Question,
    ) -> Result<Answer<W::Output, W::Refusal>, Error>
    where
        P: Declares<Producer, W>;

    /// As [`AskOnce::once`].
    fn save<W: WorthRecipe<Refusal = NoRefusal>>(
        &self,
        pin: &PinnedSnapshot<P>,
        question: impl Into<W::Question>,
    ) -> Result<W::Output, Error>
    where
        P: Declares<Producer, W>,
    {
        Ok(answered(self.persist::<W>(pin, &question.into())?))
    }
}

impl<P: worth_query_decl::lowering::ProgramScope> SaveOnce<P> for MemoWriter<P> {
    fn persist<W: WorthRecipe>(
        &self,
        pin: &PinnedSnapshot<P>,
        question: &W::Question,
    ) -> Result<Answer<W::Output, W::Refusal>, Error>
    where
        P: Declares<Producer, W>,
    {
        on_pin(pin, |job| self.persist_answer::<W>(job, question))
    }
}

impl<P: worth_query_decl::lowering::ProgramScope> SaveOnce<P> for Home<P> {
    fn persist<W: WorthRecipe>(
        &self,
        pin: &PinnedSnapshot<P>,
        question: &W::Question,
    ) -> Result<Answer<W::Output, W::Refusal>, Error>
    where
        P: Declares<Producer, W>,
    {
        OpsHome::new(self).memo_writer().persist::<W>(pin, question)
    }
}
