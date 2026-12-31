//! Assertions local to the host suite. Userland shares only the job callers.
#[path = "question_job.rs"]
mod question_job;

pub use question_job::{answered, on_pin, AskOnce, SaveOnce};
use worth_query_decl::lowering::{Declares, Producer, WorthRecipe};
use worth_query_decl::Answer;
use worth_query_host::{Home, PinnedSnapshot};

/// `ask`'s answer, and how often `W` ran for whoever holds `pin` meanwhile.
pub fn runs<P, W: WorthRecipe, T>(
    home: &Home<P>,
    pin: &PinnedSnapshot<P>,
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
pub fn taken<T, R: std::fmt::Debug>(answer: Answer<T, R>) -> T {
    match answer {
        Answer::Answered(answer) => answer,
        Answer::Declined(refusal) => panic!("declined: {refusal:?}"),
    }
}
