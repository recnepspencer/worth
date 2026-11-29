//! Preserve ordinary output failure recovery through the actual HTTP projection.
use super::*;

#[test]
fn ordinary_output_failures_preserve_recovery_actions() {
    for (cause, expected, status) in [
        (
            WorthQueryOutputDemandDenialKind::RetentionBudgetExceeded,
            BankHttpDenial::new(Kind::ResourceExhausted, Next::NarrowRequest),
            429,
        ),
        (
            WorthQueryOutputDemandDenialKind::Cancelled,
            BankHttpDenial::new(Kind::Cancelled, Next::Retry),
            408,
        ),
        (
            WorthQueryOutputDemandDenialKind::RequiredSuccessorStateUnavailable,
            BankHttpDenial::new(Kind::InternalDenied, Next::None),
            500,
        ),
        (
            WorthQueryOutputDemandDenialKind::ForeignDemand,
            BankHttpDenial::new(Kind::Stale, Next::Refresh),
            409,
        ),
    ] {
        let answer = query_denial(BankApplicationQueryDenial::OutputSettlement(cause));
        assert_eq!(answer, expected);
        assert_eq!(
            super::super::operator_denial::response_status(answer.kind).as_u16(),
            status
        );
    }
    assert_eq!(
        super::super::operator_denial::response_status(Kind::Unavailable),
        axum::http::StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(
        super::super::relational_execution_denial::denial(
            worth_query_host::facade::primary_graph::RelationalExecutionDenialCause::AllocationFailed
        ),
        BankHttpDenial::new(Kind::Unavailable, Next::Retry)
    );
}

// Descriptive denial inputs exercise only the Query-to-Bank and HTTP projections.
#[test]
fn required_output_structure_denials_preserve_source_and_terminal_posture() {
    use worth_query_host::facade::{
        home_program_transition::{EntityId, PartitionId},
        primary_graph::WorthQueryOutputDemandDenialKind as Query,
    };
    let source = EntityId::new(PartitionId::new(1), 0, 1);
    for cause in [
        Query::CyclicRequiredOutputOccurrences { source },
        Query::RequiredOutputParentUnavailable { source },
    ] {
        let answer = query_denial(BankApplicationQueryDenial::OutputSettlement(cause));
        assert_eq!(
            answer,
            BankHttpDenial::new(Kind::InternalDenied, Next::None)
        );
        assert_eq!(
            super::super::operator_denial::response_status(answer.kind),
            axum::http::StatusCode::INTERNAL_SERVER_ERROR
        );
    }
}
