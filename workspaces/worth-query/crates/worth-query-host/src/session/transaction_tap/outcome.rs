//! A refused call's structural outcome: its owner's report code, category
//! and the code of the application rule that refused. Never a message.

use worth_execution::report::Reportable;
use worth_query_execution::facade::primary_graph::WorthQueryApplicationUncommitted as Uncommitted;
use worth_query_publication::facade::application_entry::WorthQueryEditEnvelopeOutcome as Envelope;
use worth_query_publication::facade::host_integration::stock_domain_refusal_code;

use crate::application_home::diagnostics::TransactionOutcome;
use crate::refusal_summary::{refusal_category, WorthQueryRefusalCategory as Category};
use crate::session::WorthQuerySessionRunDenial;

/// The session run's own code, for refusals no inner owner reports.
const RUN_REPORT_CODE: &str = "query.host.session.run";
/// A batch's own code, for settled envelopes no inner owner reports.
const BATCH_REPORT_CODE: &str = "query.host.session.batch";

/// A run's refusal. A domain denial names its code when the binding denies
/// with a stock carrier; an application's own denial type names none.
pub(super) fn run_refusal<D: 'static>(
    denial: &WorthQuerySessionRunDenial<D>,
) -> TransactionOutcome {
    use WorthQuerySessionRunDenial as Run;
    match denial {
        Run::Request(cause) => reported_refusal(cause),
        Run::Uncommitted(cause) => uncommitted(cause),
        Run::DomainDenied(denial) => {
            let code = stock_domain_refusal_code(denial);
            let category = code.as_ref().map(|_| Category::Validation);
            refused(RUN_REPORT_CODE, category, code)
        }
        Run::Cancelled | Run::DeadlineExceeded => {
            refused(RUN_REPORT_CODE, Some(Category::Interrupted), None)
        }
        Run::AlreadyCommitted(_)
        | Run::RecoveredCommitted(_)
        | Run::IdempotencyIntentDrift
        | Run::AutoIdempotencyKeysExhausted => {
            refused(RUN_REPORT_CODE, Some(Category::Conflict), None)
        }
    }
}

/// A batch that settled without committing.
pub(super) fn batch_refusal(outcome: &Envelope) -> TransactionOutcome {
    match outcome {
        Envelope::Uncommitted(cause) => uncommitted(cause),
        Envelope::DomainDenied(denial) => TransactionOutcome::Refused {
            report_code: denial.report_code().as_str().to_owned(),
            category: Some(refusal_category(denial)),
            domain_refusal_code: denial.domain_refusal_code().map(str::to_owned),
        },
        Envelope::StageExecutionDenied(denial) => reported_refusal(denial),
        Envelope::Cancelled { .. } | Envelope::DeadlineExceeded { .. } => {
            refused(BATCH_REPORT_CODE, Some(Category::Interrupted), None)
        }
        Envelope::AlreadyCommitted(_)
        | Envelope::RecoveredCommitted(_)
        | Envelope::IdempotencyIntentDrift
        | Envelope::AdmissionBasisChanged(_) => {
            refused(BATCH_REPORT_CODE, Some(Category::Conflict), None)
        }
        Envelope::Committed(_)
        | Envelope::Unseen
        | Envelope::StageAfterProducer(_)
        | Envelope::CyclicStages(_)
        | Envelope::Empty => refused(BATCH_REPORT_CODE, None, None),
    }
}

pub(super) fn reported_refusal(denial: &dyn Reportable) -> TransactionOutcome {
    TransactionOutcome::Refused {
        report_code: denial.report_code().as_str().to_owned(),
        category: Some(refusal_category(denial)),
        domain_refusal_code: None,
    }
}

/// An uncommitted attempt, naming the refusing invariant's code.
fn uncommitted(cause: &Uncommitted) -> TransactionOutcome {
    let mut outcome = reported_refusal(cause);
    if let (
        TransactionOutcome::Refused {
            domain_refusal_code,
            ..
        },
        Uncommitted::Denied(denial),
    ) = (&mut outcome, cause)
    {
        *domain_refusal_code = denial
            .domain_refusal()
            .map(|refusal| refusal.code().to_owned());
    }
    outcome
}

fn refused(
    report_code: &str,
    category: Option<Category>,
    domain_refusal_code: Option<String>,
) -> TransactionOutcome {
    TransactionOutcome::Refused {
        report_code: report_code.to_owned(),
        category,
        domain_refusal_code,
    }
}
