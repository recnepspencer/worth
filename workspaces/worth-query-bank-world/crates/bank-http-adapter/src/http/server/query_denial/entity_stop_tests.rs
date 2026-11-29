//! Entity resolution uses the shipped HTTP instruction and wire status/code.
use super::{entity, Entity, Kind, Next, Resolve};
use worth_query_host::facade::primary_graph::RelationalExecutionDenialCause as Native;

fn assert_answer(cause: Native, kind: Kind, action: Next, status: u16, code: &str) {
    let answer = entity(&Entity::new(Resolve::Stopped(cause), "private subject"));
    assert_eq!(
        answer,
        super::super::super::protocol::BankHttpDenial::new(kind, action)
    );
    assert_eq!(
        super::super::operator_denial::response_status(answer.kind).as_u16(),
        status
    );
    assert_eq!(
        serde_json::to_value(answer).unwrap(),
        serde_json::json!({"kind":code, "next_action": serde_json::to_value(action).unwrap()})
    );
}
#[test]
fn entity_stop_controls_keep_retry_status_and_wire_code() {
    assert_answer(
        Native::Cancelled,
        Kind::Cancelled,
        Next::Retry,
        408,
        "cancelled",
    );
    assert_answer(
        Native::DeadlineElapsed,
        Kind::DeadlineExceeded,
        Next::Retry,
        408,
        "deadline_exceeded",
    );
}
#[test]
fn entity_stop_request_ceilings_ask_for_correction() {
    for denial in [
        Native::DeclaredMemoryExhausted {
            requested: 43,
            admitted: 17,
        },
        Native::PolicyMemoryExhausted {
            requested: 43,
            admitted: 17,
            ancestor: 2,
        },
    ] {
        assert_answer(
            denial,
            Kind::MalformedRequest,
            Next::CorrectRequest,
            400,
            "malformed_request",
        );
    }
}
#[test]
fn entity_stop_process_pressure_keeps_retry() {
    assert_answer(
        Native::ProcessMemoryExhausted {
            requested: 43,
            admitted: 17,
        },
        Kind::Unavailable,
        Next::Retry,
        503,
        "unavailable",
    );
}

#[test]
fn entity_stop_misuse_names_the_operator() {
    assert_answer(
        Native::UnrelatedNestedLease,
        Kind::InternalDenied,
        Next::ContactOperator,
        500,
        "internal_denied",
    );
}

#[test]
fn entity_stop_work_keeps_master_narrow_request_status_and_code() {
    assert_answer(
        Native::WorkExhausted,
        Kind::ResourceExhausted,
        Next::NarrowRequest,
        429,
        "resource_exhausted",
    );
}
