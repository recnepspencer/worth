use super::*;
use std::error::Error;
use worth_execution::report::{DenialClass, DiagnosticDetail, ReportProjection};
use worth_query_execution::facade::primary_graph::{
    WorthQueryPrimaryGraphInstallationDenialKind, WorthQueryProviderSessionControlStopKind,
};

#[test]
fn home_preparation_preserves_cancelled_installation_and_redacts_the_subject() {
    let subject = "private installed graph identity";
    let graph = WorthQueryPrimaryGraphInstallationDenial::new(
        WorthQueryPrimaryGraphInstallationDenialKind::ExecutionControlStopped {
            kind: WorthQueryProviderSessionControlStopKind::Cancelled,
        },
        subject,
    );
    let denial = WorthQueryApplicationPreparationDenial::Contributions(graph);
    let cause = denial.source().unwrap();
    assert_eq!(
        cause
            .downcast_ref::<WorthQueryPrimaryGraphInstallationDenial>()
            .unwrap()
            .subject(),
        subject,
    );
    let report = denial.to_operator_report(DiagnosticDetail::Redacted);
    assert_eq!(report.denial_class(), DenialClass::Cancelled);
    assert_eq!(report.summary(), "Operation denied.");
    assert!(!report.to_canonical_json().contains(subject));
    assert!(!denial.to_string().contains(subject));
}
