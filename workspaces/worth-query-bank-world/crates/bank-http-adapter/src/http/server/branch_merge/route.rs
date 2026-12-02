//! `POST /v1/branches/merge`. A merge that cannot be decided, and a refusal the
//! platform calls a conflict, answer `409 Conflict`; one the principal may not
//! perform answers `403`. The body is the platform's summary, never a
//! sentence of the Bank's own.
use axum::extract::{rejection::JsonRejection, State};
use axum::http::StatusCode;
use axum::Json;
use worth_query_host::facade::branches::BranchName;

use super::super::super::protocol::{
    BankHttpBranchMergeOutcome as Outcome, BankHttpBranchMergeRequest, BankHttpDenial,
    BankHttpDenialKind, BankHttpNextAction, BankHttpRefusalCategory as Category,
};
use super::super::operator_denial::response_status;
use super::super::request_admission::UnadmittedBankHttpControls;
use super::super::routes::BankHttpRouteState;
use super::execution::refusal_of;
use super::AdmittedBankHttpBranchMerge;

pub(in crate::http::server) async fn merge_branch(
    State(state): State<BankHttpRouteState>,
    request: Result<Json<BankHttpBranchMergeRequest>, JsonRejection>,
) -> (StatusCode, Json<Outcome>) {
    let Ok(Json(request)) = request else {
        return respond(Outcome::Denied {
            request_id: None,
            denial: malformed(),
        });
    };
    match admit(request, &state) {
        Ok(admitted) => respond(state.branches.merge(admitted).await),
        Err(outcome) => respond(outcome),
    }
}

fn admit(
    request: BankHttpBranchMergeRequest,
    state: &BankHttpRouteState,
) -> Result<AdmittedBankHttpBranchMerge, Outcome> {
    let controls = UnadmittedBankHttpControls {
        protocol: request.protocol,
        request_id: request.request_id,
        deadline_milliseconds: request.controls.deadline_milliseconds,
    }
    .admit(state.maximum_deadline, &state.clock)
    .map_err(|rejected| Outcome::Denied {
        request_id: rejected.request_id,
        denial: rejected.denial,
    })?;
    let source = BranchName::new(&request.source).map_err(|refused| Outcome::Refused {
        request_id: controls.request_id.clone(),
        refusal: refusal_of(&refused),
    })?;
    Ok(AdmittedBankHttpBranchMerge {
        request_id: controls.request_id,
        credential: request.credential,
        source,
        deadline: controls.deadline,
    })
}

fn respond(outcome: Outcome) -> (StatusCode, Json<Outcome>) {
    let status = match &outcome {
        Outcome::Merged { .. } | Outcome::AlreadyCurrent { .. } => StatusCode::OK,
        Outcome::Conflicted { .. } => StatusCode::CONFLICT,
        Outcome::Refused { refusal, .. } => status(refusal.category),
        Outcome::Denied { denial, .. } => response_status(denial.kind),
        Outcome::OutcomeUnknown { .. } => StatusCode::ACCEPTED,
    };
    (status, Json(outcome))
}

const fn status(category: Category) -> StatusCode {
    match category {
        Category::Conflict => StatusCode::CONFLICT,
        Category::PermissionDenied => StatusCode::FORBIDDEN,
        Category::SessionExpired => StatusCode::UNAUTHORIZED,
        Category::NotFound => StatusCode::NOT_FOUND,
        Category::Validation => StatusCode::UNPROCESSABLE_ENTITY,
        Category::Capacity => StatusCode::TOO_MANY_REQUESTS,
        Category::Interrupted => StatusCode::REQUEST_TIMEOUT,
        Category::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
        Category::Unsupported => StatusCode::NOT_IMPLEMENTED,
        Category::Storage | Category::Internal => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

fn malformed() -> BankHttpDenial {
    BankHttpDenial::new(
        BankHttpDenialKind::MalformedRequest,
        BankHttpNextAction::CorrectRequest,
    )
}
