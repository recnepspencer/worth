//! Demand an installed, infallible question at the held revision.
use worth_query_decl::lowering::{Declares, NoRefusal, Producer, QuestionSpec};
use worth_query_decl::Reply;
use worth_query_host::{Error, ReadHead};
use worth_query_ops::ReadHeadOpsExt;

pub(super) fn ask<P, W: QuestionSpec<Refusal = NoRefusal>>(
    pin: &ReadHead<P>,
    question: &W::Question,
) -> Result<W::Output, Error>
where
    P: Declares<Producer, W>,
{
    let Reply::Answered(value) = pin.with_job(|job| job.ask::<W>(question))?;
    Ok(value)
}
