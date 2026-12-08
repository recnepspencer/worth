use http::{header, HeaderValue, StatusCode};
use serde::Serialize;
use worth_foundational::facade::RecordedCommitIdentity;
use worth_query_host::facade::{
    primary_graph::WorthQueryApplicationUncommitted, ExpectedHeadToken, WorthQuerySessionCommit,
    WorthQuerySessionRunDenial, WorthQueryUserFacingRefusal,
};

use super::{
    commit_coordinate, json, HttpDisclosurePosture, HttpResponse, IntoHttpProblem, ProblemDetails,
};

pub(crate) fn settle<Value: Serialize, Denial: IntoHttpProblem>(
    result: Result<WorthQuerySessionCommit<Value>, WorthQuerySessionRunDenial<Denial>>,
    disclosure: HttpDisclosurePosture,
) -> HttpResponse {
    use WorthQuerySessionRunDenial as Run;
    let refusal = match result {
        Ok(commit) => {
            return committed(
                StatusCode::CREATED,
                Some(commit.receipt().head_token()),
                (*commit.revision()).into(),
                commit.result(),
            );
        }
        Err(Run::AlreadyCommitted(receipt)) => {
            return replayed(
                Some(receipt.head_token()),
                (*receipt.committed_product_publication().composite_commit()).into(),
            )
        }
        Err(Run::RecoveredCommitted(receipt)) => {
            return replayed(
                receipt.head_token(),
                receipt.new_product_head().selected_commit(),
            )
        }
        Err(Run::DomainDenied(denial)) => denial.into_http_problem(),
        Err(Run::IdempotencyIntentDrift) => ProblemDetails::intent_drift(),
        Err(Run::HeadMoved) => ProblemDetails::head_moved(),
        Err(Run::AutoIdempotencyKeysExhausted) => ProblemDetails::conflict(),
        Err(Run::Cancelled) => ProblemDetails::cancelled(),
        Err(Run::DeadlineExceeded) => ProblemDetails::timeout(),
        Err(Run::Request(denial)) => {
            ProblemDetails::from_summary(denial.user_summary(), disclosure)
        }
        Err(Run::Uncommitted(denial)) => {
            use worth_query_host::facade::primary_graph::WorthQueryApplicationCommitDenialKind as Kind;
            match denial.as_ref() {
                WorthQueryApplicationUncommitted::Denied(cause) => match cause.kind() {
                    Kind::ExpectedHeadMoved => ProblemDetails::head_moved(),
                    Kind::IdempotencyIntentDrift => ProblemDetails::intent_drift(),
                    _ => ProblemDetails::from_summary(denial.user_summary(), disclosure),
                },
                _ => ProblemDetails::from_summary(denial.user_summary(), disclosure),
            }
        }
    };
    refusal.into_response()
}

fn replayed(head: Option<ExpectedHeadToken>, commit: RecordedCommitIdentity) -> HttpResponse {
    let mut response = committed(StatusCode::OK, head, commit, &());
    response.headers_mut().insert(
        "x-worth-idempotency-replayed",
        HeaderValue::from_static("true"),
    );
    response
}

fn committed(
    status: StatusCode,
    head: Option<ExpectedHeadToken>,
    commit: RecordedCommitIdentity,
    value: &impl Serialize,
) -> HttpResponse {
    let mut response = json(status, value);
    if response.status() != status {
        return response;
    }
    let tag = match commit {
        RecordedCommitIdentity::Home(commit) => {
            let coordinate = commit_coordinate::encode(commit);
            response.headers_mut().insert(
                "x-worth-commit",
                HeaderValue::from_str(&coordinate).expect("commit coordinate is visible ASCII"),
            );
            head.and_then(ExpectedHeadToken::to_opaque_string)
                .unwrap_or(coordinate)
        }
        RecordedCommitIdentity::Memory { owner, ordinal } => {
            format!("worth-memory-commit-v1.{owner}.{ordinal}")
        }
    };
    response.headers_mut().insert(
        header::ETAG,
        HeaderValue::from_str(&format!("\"{tag}\"")).expect("opaque head is visible ASCII"),
    );
    response
}
