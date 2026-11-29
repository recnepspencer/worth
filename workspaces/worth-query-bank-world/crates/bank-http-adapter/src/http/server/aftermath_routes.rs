use std::time::Duration;

use axum::extract::{rejection::JsonRejection, State};
use axum::http::StatusCode;
use axum::Json;
use bank_domain::estate::{EstateAction, EstateCaseId, EstateDisbursement};
use bank_domain::model::{AccountId, BankPrincipalId, Money, USD};
use bank_domain::proposals::BankIdempotencyKey;

use super::super::protocol::{
    BankHttpDenial, BankHttpEstateDisbursementOutcome, BankHttpEstateDisbursementRequest,
};
use super::operator_denial::response_status;
use super::recovery_executor::AdmittedBankHttpDisbursementRequest;
use super::recovery_routes::malformed;
use super::request_admission::UnadmittedBankHttpControls;
use super::routes::BankHttpRouteState;

pub(super) async fn disburse(
    State(state): State<BankHttpRouteState>,
    request: Result<Json<BankHttpEstateDisbursementRequest>, JsonRejection>,
) -> (StatusCode, Json<BankHttpEstateDisbursementOutcome>) {
    let request = match request {
        Ok(Json(request)) => request,
        Err(_) => return response(disbursement_denied(None, malformed())),
    };
    let admitted = match admit_disbursement(request, state.maximum_deadline, &state.clock) {
        Ok(admitted) => admitted,
        Err(outcome) => return response(outcome),
    };
    response(state.recovery.disburse(admitted).await)
}

#[allow(
    clippy::result_large_err,
    reason = "Admission preserves the by-value protocol refusal without a wrapper allocation"
)]
fn admit_disbursement(
    request: BankHttpEstateDisbursementRequest,
    maximum_deadline: Duration,
    clock: &worth_execution::MonotonicClock,
) -> Result<AdmittedBankHttpDisbursementRequest, BankHttpEstateDisbursementOutcome> {
    let action = parse_disbursement(&request)
        .ok_or_else(|| disbursement_denied(Some(request.request_id.clone()), malformed()))?;
    let controls = admit_controls(
        request.protocol,
        request.request_id,
        request.controls.deadline_milliseconds,
        maximum_deadline,
        clock,
    )
    .map_err(|(request_id, denial)| disbursement_denied(request_id, denial))?;
    let idempotency_key = BankIdempotencyKey::new(request.idempotency_key)
        .map_err(|_| disbursement_denied(Some(controls.request_id.clone()), malformed()))?;
    Ok(AdmittedBankHttpDisbursementRequest {
        request_id: controls.request_id,
        credential: request.credential,
        idempotency_key,
        action,
        deadline: controls.deadline,
    })
}

fn admit_controls(
    protocol: super::super::protocol::BankHttpProtocolVersion,
    request_id: String,
    deadline_milliseconds: u64,
    maximum_deadline: Duration,
    clock: &worth_execution::MonotonicClock,
) -> Result<super::request_admission::AdmittedBankHttpControls, (Option<String>, BankHttpDenial)> {
    UnadmittedBankHttpControls {
        protocol,
        request_id,
        deadline_milliseconds,
    }
    .admit(maximum_deadline, clock)
    .map_err(|rejected| (rejected.request_id, rejected.denial))
}

fn parse_disbursement(request: &BankHttpEstateDisbursementRequest) -> Option<EstateAction> {
    let amount = Money::<USD>::from_minor(request.amount_minor_units).ok()?;
    EstateDisbursement::new(
        EstateCaseId::parse_canonical_text(&request.estate)?,
        AccountId::parse_canonical_text(&request.source_account)?,
        AccountId::parse_canonical_text(&request.destination_account)?,
        BankPrincipalId::parse_canonical_text(&request.beneficiary)?,
        amount,
    )
    .ok()
    .map(EstateAction::DisburseEstate)
}

fn disbursement_denied(
    request_id: Option<String>,
    denial: BankHttpDenial,
) -> BankHttpEstateDisbursementOutcome {
    BankHttpEstateDisbursementOutcome::Denied { request_id, denial }
}

fn response(
    outcome: BankHttpEstateDisbursementOutcome,
) -> (StatusCode, Json<BankHttpEstateDisbursementOutcome>) {
    let status = match &outcome {
        BankHttpEstateDisbursementOutcome::Owning { outcome } => {
            super::mutation_routes::mutation_status(outcome)
        }
        BankHttpEstateDisbursementOutcome::Denied { denial, .. } => response_status(denial.kind),
    };
    (status, Json(outcome))
}
