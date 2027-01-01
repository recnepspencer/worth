//! Assertions local to the host suite. Userland shares only the job callers.
#[path = "question_job.rs"]
mod question_job;

pub use question_job::{answered, on_pin, AskOnce, SaveOnce};
use worth_query_decl::lowering::{Declares, NoRefusal, Producer, ProgramScope, QuestionSpec};
use worth_query_decl::Reply;
use worth_query_host::{Error, ExecutionBudget, Home, ReadHead, WorldRead};
use worth_query_ops::{
    CancellationSource, JobContext, MemoWriter, OpsHome, OpsPreviewExt, ReadHeadOpsExt,
};

/// `ask`'s answer, and how often `W` ran for whoever holds `pin` meanwhile.
pub fn runs<P, W: QuestionSpec, T>(
    home: &Home<P>,
    pin: &ReadHead<P>,
    ask: impl FnOnce() -> T,
) -> (T, u64)
where
    P: worth_query_decl::lowering::ProgramScope + Declares<Producer, W>,
{
    let sample = || {
        worth_query_ops::OpsHome::new(home)
            .diagnostics()
            .question_stats::<W>(pin, None)
            .unwrap()
    };
    let before = sample();
    let answer = ask();
    (
        answer,
        sample().since(before).unwrap().settlement.executions,
    )
}

/// The answer of a recipe that did not decline.
pub fn taken<T, R: std::fmt::Debug>(answer: Reply<T, R>) -> T {
    match answer {
        Reply::Answered(answer) => answer,
        Reply::Declined(refusal) => panic!("declined: {refusal:?}"),
    }
}
