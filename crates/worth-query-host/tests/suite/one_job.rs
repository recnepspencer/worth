//! One demand as one request: a job of its own, held only to the home's
//! ceiling and never cancelled. A test of budgets or stops runs its own job.
use worth_query_decl::{Declares, NoRefusal, Producer, WorthProducer};
use worth_query_host::{
    CancellationSource, Confined, Demanded, Error, ExecutionBudget, Home, IsolatedHome, JobContext,
    MemoWriter, PinnedSnapshot, PreviewSnapshot, Reading, Work,
};

const ALL: std::num::NonZeroU64 = std::num::NonZeroU64::MAX;

/// `demand` in a job of its own on `pin`.
pub fn on_pin<P, T, R>(
    pin: &PinnedSnapshot<P>,
    demand: impl FnOnce(&JobContext<'_, P>) -> Result<T, Demanded<R>>,
) -> Result<T, Demanded<R>> {
    let stop = CancellationSource::new().token();
    let job = pin.compute_job(ExecutionBudget::bounded(ALL, ALL), stop)?;
    job.run(|job| Ok(demand(job)))?.0
}

/// One demand on a snapshot.
pub trait DemandOnce<P> {
    fn demand<W: WorthProducer>(
        &self,
        reading: Reading<'_>,
        evaluate: impl FnOnce(&Confined<'_, P>, &Work) -> Result<W::Output, Demanded<W::Refusal>>,
    ) -> Result<W::Output, Demanded<W::Refusal>>
    where
        P: Declares<Producer, W>;

    /// The same for a producer that declares no refusal, whose caller has
    /// only the home's to handle.
    fn ask_once<W: WorthProducer<Refusal = NoRefusal>>(
        &self,
        reading: Reading<'_>,
        evaluate: impl FnOnce(&Confined<'_, P>, &Work) -> Result<W::Output, Demanded<NoRefusal>>,
    ) -> Result<W::Output, Error>
    where
        P: Declares<Producer, W>,
    {
        Ok(self.demand::<W>(reading, evaluate)?)
    }
}

impl<P> DemandOnce<P> for PinnedSnapshot<P> {
    fn demand<W: WorthProducer>(
        &self,
        reading: Reading<'_>,
        evaluate: impl FnOnce(&Confined<'_, P>, &Work) -> Result<W::Output, Demanded<W::Refusal>>,
    ) -> Result<W::Output, Demanded<W::Refusal>>
    where
        P: Declares<Producer, W>,
    {
        on_pin(self, |job| job.produce::<W>(reading, evaluate))
    }
}

impl<P> DemandOnce<P> for PreviewSnapshot<'_, P> {
    fn demand<W: WorthProducer>(
        &self,
        reading: Reading<'_>,
        evaluate: impl FnOnce(&Confined<'_, P>, &Work) -> Result<W::Output, Demanded<W::Refusal>>,
    ) -> Result<W::Output, Demanded<W::Refusal>>
    where
        P: Declares<Producer, W>,
    {
        self.with_job(|job| Ok(job.produce::<W>(reading, evaluate)))?
    }
}

/// One persisted demand on a snapshot.
pub trait PersistOnce<P> {
    fn persist<W: WorthProducer>(
        &self,
        pin: &PinnedSnapshot<P>,
        reading: Reading<'_>,
        evaluate: impl FnOnce(&Confined<'_, P>, &Work) -> Result<W::Output, Demanded<W::Refusal>>,
    ) -> Result<W::Output, Demanded<W::Refusal>>
    where
        P: Declares<Producer, W>;

    /// As [`DemandOnce::ask_once`].
    fn save<W: WorthProducer<Refusal = NoRefusal>>(
        &self,
        pin: &PinnedSnapshot<P>,
        reading: Reading<'_>,
        evaluate: impl FnOnce(&Confined<'_, P>, &Work) -> Result<W::Output, Demanded<NoRefusal>>,
    ) -> Result<W::Output, Error>
    where
        P: Declares<Producer, W>,
    {
        Ok(self.persist::<W>(pin, reading, evaluate)?)
    }
}

macro_rules! persist_once {
    ($($writer:ident),*) => {$(
        impl<P> PersistOnce<P> for $writer<P> {
            fn persist<W: WorthProducer>(
                &self,
                pin: &PinnedSnapshot<P>,
                reading: Reading<'_>,
                evaluate: impl FnOnce(&Confined<'_, P>, &Work) -> Result<W::Output, Demanded<W::Refusal>>,
            ) -> Result<W::Output, Demanded<W::Refusal>>
            where
                P: Declares<Producer, W>,
            {
                on_pin(pin, |job| self.produce_persisted::<W>(job, reading, evaluate))
            }
        }
    )*};
}
persist_once!(Home, IsolatedHome, MemoWriter);
