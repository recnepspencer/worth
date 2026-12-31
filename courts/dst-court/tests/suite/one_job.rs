//! Demand an installed, infallible question at the held revision.
use worth_query_decl::lowering::{Declares, NoRefusal, Producer, WorthRecipe};
use worth_query_decl::Answer;
use worth_query_host::{Error, PinnedSnapshot};
use worth_query_ops::PinnedSnapshotOpsExt;

pub(super) fn ask<P, W: WorthRecipe<Refusal = NoRefusal>>(
    pin: &PinnedSnapshot<P>,
    question: &W::Question,
) -> Result<W::Output, Error>
where
    P: Declares<Producer, W>,
{
    let Answer::Answered(value) = pin.with_job(|job| job.ask::<W>(question))?;
    Ok(value)
}
