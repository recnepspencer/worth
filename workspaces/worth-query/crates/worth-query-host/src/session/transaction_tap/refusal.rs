//! A refused write's structural cause: its owner's report code, category,
//! the application rule's code and the installed invariant that refused.
//! Each write path names its own classifier; none renders a message.
use worth_execution::report::Reportable;
use worth_query_execution::facade::primary_graph::WorthQueryApplicationUncommitted as Uncommitted;
use worth_query_publication::facade::application_entry::{
    WorthQueryApplicationMutationOutcome as Mutation,
    WorthQueryApplicationRetainedMutationOutcome as Retained,
    WorthQueryEditEnvelopeExecutionDenial, WorthQueryEditEnvelopeOutcome as Envelope,
};
use worth_query_publication::facade::host_integration::stock_domain_refusal_code;

use crate::application_home::diagnostics::RefusalFacts as Facts;
use crate::refusal_summary::{
    refusal_category, WorthQueryRefusalCategory as Category, WorthQueryUserFacingRefusal,
};
use crate::session::{
    WorthQuerySessionRunDenial as Run, WorthQuerySessionWorkflowBirthDenial as Birth,
    WorthQuerySessionWorkflowOperationDenial as Operation,
};

/// The session run's own code, for refusals no inner owner reports.
const RUN: &str = "query.host.session.run";
/// A batch's own code, for settled envelopes no inner owner reports.
const BATCH: &str = "query.host.session.batch";
/// A workflow call's own code, for a spec the Home has not retained.
const WORKFLOW: &str = "query.host.session.workflow";

/// A sourceless run's result.
pub(crate) fn run<T, D: 'static>(result: &Result<T, Run<D>>) -> Option<Facts> {
    result.as_ref().err().map(run_denial)
}

/// A pinned run's result: a retained outcome that did not commit refused.
pub(crate) fn retained<D: 'static, V>(result: &Result<Retained<D, V>, Run<D>>) -> Option<Facts> {
    match result {
        Ok(Retained::Committed { .. }) => None,
        Ok(Retained::Other(outcome)) => mutation(outcome),
        Err(denial) => Some(run_denial(denial)),
    }
}

/// A batch's result. An author's own refusal discards the draft before
/// anything is submitted, so it is not a refused write.
pub(crate) fn batch<E>(
    result: &Result<Result<Envelope, E>, WorthQueryEditEnvelopeExecutionDenial>,
) -> Option<Facts> {
    match result {
        Ok(Err(_)) | Ok(Ok(Envelope::Committed(_))) => None,
        Ok(Ok(settled)) => Some(envelope(settled)),
        Err(denial) => Some(reported(denial)),
    }
}

/// A workflow birth's result. A creator that committed but named no
/// instance already reported its commit, so it is not a refused write.
pub(crate) fn birth<T, D: 'static>(result: &Result<T, Birth<D>>) -> Option<Facts> {
    Some(match result.as_ref().err()? {
        Birth::WorkflowNotRetained => Facts::new(WORKFLOW, Some(Category::NotFound)),
        Birth::Preparation(denial) => reported(denial),
        Birth::Binding(denial) => reported(denial),
        Birth::Run(denial) => run_denial(denial),
        Birth::Instance(_) => return None,
    })
}

/// A workflow operation's result.
pub(crate) fn operation<T, D: 'static>(result: &Result<T, Operation<D>>) -> Option<Facts> {
    Some(match result.as_ref().err()? {
        Operation::WorkflowNotRetained => Facts::new(WORKFLOW, Some(Category::NotFound)),
        Operation::Binding(denial) => reported(denial),
        Operation::Run(denial) => run_denial(denial),
    })
}

/// A refusal summarized through its user-facing refusal and operator report.
pub(crate) fn summarized<T, E: WorthQueryUserFacingRefusal>(
    result: &Result<T, E>,
    owner: &str,
) -> Option<Facts> {
    let summary = result.as_ref().err()?.user_summary();
    let mut facts = Facts::new(summary.code().unwrap_or(owner), Some(summary.category()));
    facts.domain_refusal_code = summary
        .domain_refusal()
        .map(|refusal| refusal.code().to_owned());
    Some(facts)
}

fn mutation<D: 'static, V>(outcome: &Mutation<D, V>) -> Option<Facts> {
    Some(match outcome {
        Mutation::Committed { .. } => return None,
        Mutation::DomainDenied(denial) => domain(denial),
        Mutation::Commit(cause) => uncommitted(cause),
        Mutation::Cancelled | Mutation::DeadlineExceeded => {
            Facts::new(RUN, Some(Category::Interrupted))
        }
        Mutation::AlreadyCommitted(_)
        | Mutation::RecoveredCommitted(_)
        | Mutation::IdempotencyIntentDrift => Facts::new(RUN, Some(Category::Conflict)),
    })
}

/// A run's refusal. A domain denial names its code when the binding denies
/// with a stock carrier; an application's own denial type names none.
pub(crate) fn run_denial<D: 'static>(denial: &Run<D>) -> Facts {
    match denial {
        Run::Request(cause) => reported(cause.as_ref()),
        Run::Uncommitted(cause) => uncommitted(cause),
        Run::DomainDenied(denial) => domain(denial.as_ref()),
        Run::Cancelled | Run::DeadlineExceeded => Facts::new(RUN, Some(Category::Interrupted)),
        Run::AlreadyCommitted(_)
        | Run::RecoveredCommitted(_)
        | Run::HeadMoved
        | Run::IdempotencyIntentDrift
        | Run::AutoIdempotencyKeysExhausted => Facts::new(RUN, Some(Category::Conflict)),
    }
}

fn domain<D: 'static>(denial: &D) -> Facts {
    let code = stock_domain_refusal_code(denial);
    let mut facts = Facts::new(RUN, code.as_ref().map(|_| Category::Validation));
    facts.domain_refusal_code = code;
    facts
}

fn envelope(outcome: &Envelope) -> Facts {
    match outcome {
        Envelope::Uncommitted(cause) => uncommitted(cause),
        Envelope::DomainDenied(denial) => {
            let mut facts = reported(denial);
            facts.domain_refusal_code = denial.domain_refusal_code().map(str::to_owned);
            facts
        }
        Envelope::StageExecutionDenied(denial) => reported(denial),
        Envelope::Cancelled { .. } | Envelope::DeadlineExceeded { .. } => {
            Facts::new(BATCH, Some(Category::Interrupted))
        }
        Envelope::AlreadyCommitted(_)
        | Envelope::RecoveredCommitted(_)
        | Envelope::IdempotencyIntentDrift
        | Envelope::AdmissionBasisChanged(_) => Facts::new(BATCH, Some(Category::Conflict)),
        Envelope::Committed(_)
        | Envelope::Unseen
        | Envelope::StageAfterProducer(_)
        | Envelope::CyclicStages(_)
        | Envelope::Empty => Facts::new(BATCH, None),
    }
}

pub(crate) fn reported(denial: &dyn Reportable) -> Facts {
    Facts::new(
        denial.report_code().as_str(),
        Some(refusal_category(denial)),
    )
}

/// An uncommitted attempt, naming the refusing invariant and its code.
pub(crate) fn uncommitted(cause: &Uncommitted) -> Facts {
    let mut facts = reported(cause);
    if let Uncommitted::Denied(denial) = cause {
        facts.domain_refusal_code = denial
            .domain_refusal()
            .map(|refusal| refusal.code().to_owned());
        facts.rule = denial
            .custom_invariant_violation_identity()
            .map(|identity| identity.rule_id.as_str().to_owned());
    }
    facts
}
