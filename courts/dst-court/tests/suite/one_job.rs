//! One memo demand as one request, held only to the home's ceiling.
use worth_query_decl::{Declares, NoRefusal, Producer, WorthProducer};
use worth_query_host::{
    CancellationSource, Confined, Demanded, Error, ExecutionBudget, PinnedSnapshot, Reading, Work,
};

const ALL: std::num::NonZeroU64 = std::num::NonZeroU64::MAX;

pub(super) fn ask<P, W: WorthProducer<Refusal = NoRefusal>>(
    pin: &PinnedSnapshot<P>,
    reading: Reading<'_>,
    evaluate: impl FnOnce(&Confined<'_, P>, &Work) -> Result<W::Output, Demanded<NoRefusal>>,
) -> Result<W::Output, Error>
where
    P: Declares<Producer, W>,
{
    let stop = CancellationSource::new().token();
    let job = pin.compute_job(ExecutionBudget::bounded(ALL, ALL), stop)?;
    let (answer, _) = job.run(|job| Ok(job.produce::<W>(reading, evaluate)?))?;
    Ok(answer)
}
