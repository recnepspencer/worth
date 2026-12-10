//! A verified delivery's run, once per idempotency key:
//!
//! - executed: the action and its receipt commit together; the receipt is
//!   a home row, so the commit is synced before it returns (power-loss
//!   durable), and only then is `200` sent;
//! - a domain refusal (an invariant, a value, an authorization) records a
//!   terminal rejected receipt in a commit of its own, and every retry of
//!   the message answers the same rejection without running the handler;
//! - a race (a row not yet visible, contention, a stop, a closing home)
//!   records nothing and answers `429`/`503`, so a retry runs afresh;
//! - a cached receipt is answered only after the tenant's read authority
//!   on the branch is checked again, exactly as before the first run.

use aws_lc_rs::digest::{Context, Digest, SHA256};
use worth_query_host::{Error as HostError, Home, KeyedOutcome, Session, MAIN};

use super::{ParsedEnvelope, WebhookDelivery, WebhookRoute};
use crate::message::HttpResponse;
use crate::problem::{quoted, ProblemDetails, ProblemKind};

/// The header telling the sender whether a cached receipt answered.
const REPLAYED: &str = "worth-webhook-replayed";

/// What one delivery came to.
enum Answer {
    Accepted { replayed: bool },
    Rejected { replayed: bool },
    Refused(ProblemDetails),
}

/// How a handler refusal is recorded.
enum Refusal {
    /// The domain refused: a terminal rejected receipt.
    Terminal,
    /// A race or a stop: nothing recorded; the sender retries.
    Retry(ProblemDetails),
}

/// Every front-door refusal by how a webhook records it. Each variant is
/// named, so a new refusal is classified here or does not compile.
fn classify(error: &HostError) -> Refusal {
    match error {
        HostError::Invariant { .. } | HostError::Declaration(_) | HostError::Authz(_) => {
            Refusal::Terminal
        }
        HostError::StepUpRequired(_) | HostError::Cursor(_) | HostError::BranchName { .. } => {
            Refusal::Terminal
        }
        HostError::UnknownCommit(_) | HostError::UnknownBookmark => Refusal::Terminal,
        // Visibility: the row the message names is not visible yet.
        HostError::NotFound(_) | HostError::Withheld { .. } => {
            Refusal::Retry(ProblemKind::Unavailable.into())
        }
        HostError::Contended { .. } => Refusal::Retry(ProblemKind::RetryLater.into()),
        HostError::Exec(_)
        | HostError::Relational(_)
        | HostError::Store(_)
        | HostError::GestureOpen(_) => Refusal::Retry(ProblemKind::Unavailable.into()),
        HostError::HomeClosed | HostError::HoldersRemain(_) => {
            Refusal::Retry(ProblemKind::Unavailable.into())
        }
        // The program is misconfigured: no receipt, so a fixed program
        // still runs the message.
        HostError::Unsupported { .. }
        | HostError::Undeclared { .. }
        | HostError::UndeclaredWrite { .. } => Refusal::Retry(ProblemKind::Internal.into()),
        HostError::SpeculativeEffect { .. } | HostError::Poisoned => {
            Refusal::Retry(ProblemKind::Internal.into())
        }
    }
}

fn digest32(digest: &Digest) -> [u8; 32] {
    let mut out = [0u8; 32];
    for (byte, from) in out.iter_mut().zip(digest.as_ref()) {
        *byte = *from;
    }
    out
}

/// SHA-256 over `domain` and length-prefixed `parts`.
fn sha256(domain: &str, parts: &[&[u8]]) -> [u8; 32] {
    let mut context = Context::new(&SHA256);
    context.update(domain.as_bytes());
    for part in parts {
        context.update(&u64::try_from(part.len()).unwrap_or(u64::MAX).to_le_bytes());
        context.update(part);
    }
    digest32(&context.finish())
}

/// The keyed run of one message: its namespaced key and the request
/// digests an accepted and a rejected receipt bind.
struct Keys {
    key: [u8; 32],
    accept: [u8; 32],
    reject: [u8; 32],
}

impl Keys {
    fn of(envelope: &ParsedEnvelope, endpoint: &str, input: &[u8]) -> Self {
        let epoch = envelope.epoch.to_le_bytes();
        let key = sha256(
            "worth.http.webhook.key.v1",
            &[
                envelope.audience.as_bytes(),
                endpoint.as_bytes(),
                &epoch,
                envelope.message_id.as_bytes(),
            ],
        );
        let request = sha256("worth.http.webhook.request.v1", &[input]);
        Self {
            key,
            accept: sha256("worth.http.webhook.accept.v1", &[&request]),
            reject: sha256("worth.http.webhook.reject.v1", &[&request]),
        }
    }
}

/// A verified delivery and the principal it acts as.
pub(crate) struct Verified<'a> {
    pub(crate) principal: worth_query_host::EntityId,
    pub(crate) endpoint: &'a str,
    pub(crate) envelope: &'a ParsedEnvelope,
    pub(crate) input: &'a [u8],
    pub(crate) body: &'a [u8],
}

/// Runs `verified` through `route` on `home` and answers the sender.
pub(crate) fn deliver<P>(
    home: &Home<P>,
    route: &WebhookRoute<P>,
    verified: &Verified<'_>,
) -> HttpResponse {
    let answer = match home.session(verified.principal) {
        Ok(session) => run(&session, route, verified),
        Err(error) => Answer::Refused(ProblemDetails::from_host(&error)),
    };
    let message = quoted(&verified.envelope.message_id);
    let (response, replayed) = match answer {
        Answer::Accepted { replayed } => (
            HttpResponse::json(format!(
                "{{\"status\":\"accepted\",\"message_id\":{message}}}"
            )),
            replayed,
        ),
        Answer::Rejected { replayed } => (
            HttpResponse::problem(
                &ProblemDetails::new(ProblemKind::WebhookRejected)
                    .with_detail("the domain refused this message; retries answer the same"),
            ),
            replayed,
        ),
        Answer::Refused(problem) => return HttpResponse::problem(&problem),
    };
    let flag = http::HeaderValue::from_static(if replayed { "true" } else { "false" });
    response.with_header(http::HeaderName::from_static(REPLAYED), flag)
}

/// The tenant's read authority on the main branch: checked before its
/// key is admitted and again before a cached receipt answers.
fn authorized<P>(session: &Session<P>) -> Result<(), Answer> {
    session
        .branches()
        .switch(MAIN)
        .map_err(|error| Answer::Refused(ProblemDetails::from_host(&error)))
}

fn run<P>(session: &Session<P>, route: &WebhookRoute<P>, verified: &Verified<'_>) -> Answer {
    if let Err(refused) = authorized(session) {
        return refused;
    }
    let keys = Keys::of(verified.envelope, verified.endpoint, verified.input);
    let delivery = WebhookDelivery {
        envelope: verified.envelope,
        body: verified.body,
    };
    let handler = route.handler();
    match session.run_with_key(keys.key, keys.accept, |write| handler(&delivery, write)) {
        Ok(KeyedOutcome::Executed((), _)) => Answer::Accepted { replayed: false },
        Ok(KeyedOutcome::Replayed { .. }) => match authorized(session) {
            Ok(()) => Answer::Accepted { replayed: true },
            Err(refused) => refused,
        },
        Ok(KeyedOutcome::Conflict) => cached_rejection(session, &keys),
        Ok(other) => unsettled(other),
        Err(error) => match classify(&error) {
            Refusal::Terminal => reject(session, &keys),
            Refusal::Retry(problem) => Answer::Refused(problem),
        },
    }
}

/// A keyed outcome that settles nothing: in flight, indeterminate or
/// beyond the retention watermark.
fn unsettled<R>(outcome: KeyedOutcome<R>) -> Answer {
    Answer::Refused(match outcome {
        KeyedOutcome::InFlight => ProblemKind::RetryLater.into(),
        KeyedOutcome::Indeterminate(_) => ProblemKind::Unavailable.into(),
        KeyedOutcome::IdempotencyUnknown => ProblemKind::IdempotencyUnknown.into(),
        KeyedOutcome::Conflict => ProblemDetails::new(ProblemKind::Conflict)
            .with_detail("the message id was used for another payload"),
        KeyedOutcome::Executed(..) | KeyedOutcome::Replayed { .. } => ProblemKind::Internal.into(),
    })
}

/// Records the terminal rejection of a refused message: its receipt and
/// nothing else, in one commit.
fn reject<P>(session: &Session<P>, keys: &Keys) -> Answer {
    match session.run_with_key(keys.key, keys.reject, |_| Ok(())) {
        Ok(KeyedOutcome::Executed((), _)) => Answer::Rejected { replayed: false },
        Ok(KeyedOutcome::Replayed { .. }) => match authorized(session) {
            Ok(()) => Answer::Rejected { replayed: true },
            Err(refused) => refused,
        },
        // A concurrent delivery of the message settled it first; its
        // retry reads that receipt.
        Ok(KeyedOutcome::Conflict) => Answer::Refused(ProblemKind::Unavailable.into()),
        Ok(other) => unsettled(other),
        Err(error) => match classify(&error) {
            Refusal::Terminal => Answer::Refused(ProblemKind::Unavailable.into()),
            Refusal::Retry(problem) => Answer::Refused(problem),
        },
    }
}

/// The key holds a receipt that is not this message's acceptance: this
/// message's terminal rejection, or another payload's receipt.
fn cached_rejection<P>(session: &Session<P>, keys: &Keys) -> Answer {
    let never = || -> Result<(), HostError> {
        Err(HostError::Unsupported {
            item: "webhook",
            why: "a settled key never runs again",
        })
    };
    match session.run_with_key(keys.key, keys.reject, |_| never()) {
        Ok(KeyedOutcome::Replayed { .. }) => match authorized(session) {
            Ok(()) => Answer::Rejected { replayed: true },
            Err(refused) => refused,
        },
        Ok(other) => unsettled(other),
        // The receipt was retired meanwhile, so the probe ran: retry.
        Err(_) => Answer::Refused(ProblemKind::Unavailable.into()),
    }
}
