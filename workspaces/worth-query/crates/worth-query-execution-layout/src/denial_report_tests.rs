use crate::facade::{WorthQuerySchemaLayoutDenial as Denial, WorthQuerySchemaLayoutDenialKind};
use worth_execution::report::{DiagnosticDetail, ReportDetail, Reportable};
use worth_relational::facade::{
    content::RelationalContentDenial, transactions::RelationalExecutionDenialCause,
};

#[test]
fn schema_layout_report_keeps_the_relational_content_source_and_redacts_the_subject() {
    let error = Denial::new(
        WorthQuerySchemaLayoutDenialKind::ContentAdmissionRejected,
        "private-content-name",
    )
    .with_content_cause(RelationalContentDenial::Execution(
        RelationalExecutionDenialCause::Cancelled,
    ));
    let error: &dyn Reportable = &error;
    let source = error.source().unwrap();
    assert!(matches!(
        source.downcast_ref::<RelationalContentDenial>(),
        Some(RelationalContentDenial::Execution(
            RelationalExecutionDenialCause::Cancelled
        ))
    ));
    assert_eq!(
        source
            .source()
            .unwrap()
            .downcast_ref::<RelationalExecutionDenialCause>(),
        Some(&RelationalExecutionDenialCause::Cancelled),
    );
    let report = error.to_operator_report(DiagnosticDetail::Redacted);
    assert_eq!(report.summary(), "Operation denied.");
    assert_eq!(report.chain().len(), 2);
    assert_eq!(report.detail(), &ReportDetail::Withheld);
    assert!(!error.to_string().contains("private-content-name"));
    assert!(!report.to_canonical_json().contains("private-content-name"));
}

// Check the denial surface independently of which failures the runtime fixtures exercise.
const _: fn() = || {
    use crate::facade::{schema_layout::*, *};
    fn assert_contract<T: Reportable + std::fmt::Display + std::error::Error>() {}
    assert_contract::<WorthQuerySchemaLayoutCause>();
    assert_contract::<WorthQuerySchemaLayoutDenial>();
    assert_contract::<worth_query_execution_foundation::facade::WorthQueryUndeclaredRecordSelection>(
    );
};
