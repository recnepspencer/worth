//! Descriptive diagnostics derive solely from the actual native physical receipt.
use worth_query_host::facade::{DiagnosticDetail, ReportProjection};
pub(super) fn describe(
    receipt: &worth_query_host::facade::primary_graph::WorthQueryApplicationManagedCleanupReceipt,
) -> super::super::protocol::BankHttpNativeCleanupDescription {
    let inspection = receipt.inspection();
    super::super::protocol::BankHttpNativeCleanupDescription {
        logical_run_identity: inspection.logical_run_identity().into(),
        run_identity: inspection.run_identity().into(),
        provider_session_identity: inspection.provider_session_identity().into(),
        resources_released: inspection.resources_released(),
    }
}

pub(super) fn failure(
    cause: &worth_query_host::facade::primary_graph::WorthQueryMutationCleanupFailure,
) -> super::super::protocol::BankHttpNativeCleanupFailureDescription {
    let report = cause.to_operator_report(DiagnosticDetail::Redacted);
    super::super::protocol::BankHttpNativeCleanupFailureDescription {
        run_identity: cause.run_identity().into(),
        graph_session_identity: cause.session_identity().as_u64().to_string(),
        failure: report.summary().to_owned(),
    }
}
