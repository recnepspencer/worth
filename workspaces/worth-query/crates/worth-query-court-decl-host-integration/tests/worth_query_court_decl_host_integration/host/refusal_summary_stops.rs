//! Nested request stops inside facade refusals keep their own meaning: a
//! cancellation or deadline reads as interrupted, a storage fault as storage,
//! never as a permission or capacity problem.
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationProjectionDenialKind, WorthQueryApplicationQueryAdmissionDenial,
    WorthQueryApplicationQueryAdmissionDenialKind, WorthQueryEntityResolutionDenial,
    WorthQueryEntityResolutionDenialKind, WorthQueryOperationAuthorizationDenial,
    WorthQueryOperationAuthorizationDenialKind, WorthQueryProviderSessionControlStopKind,
    WorthQueryValueDecodeDenial,
};
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationRequestQueryDenial,
    WorthQueryRefusalCategory as Category, WorthQueryTypedLiveRefreshDenial,
    WorthQueryUserFacingRefusal,
};
use worth_relational::facade::content::RelationalContentDenial;
use worth_relational::facade::transactions::RelationalExecutionDenialCause;
fn assert_category(refusal: &dyn WorthQueryUserFacingRefusal, category: Category) {
    let message = refusal.user_message();
    assert_eq!(refusal.refusal_category(), category, "{message}");
    assert!(
        !message.contains("::") && !message.contains('('),
        "{message}"
    );
}

#[test]
fn nested_cancellation_deadline_and_storage_stops_keep_their_category() {
    let resolution = |cause| {
        WorthQueryApplicationRequestQueryDenial::ScopeResolution(
            WorthQueryEntityResolutionDenial::new(
                WorthQueryEntityResolutionDenialKind::Stopped(cause),
                "Task",
            ),
        )
    };
    assert_category(
        &resolution(RelationalExecutionDenialCause::Cancelled),
        Category::Interrupted,
    );
    let corrupt = resolution(RelationalExecutionDenialCause::ContentInconsistency);
    assert_category(&corrupt, Category::Storage);
    assert!(!corrupt.retryable());
    assert_category(
        &resolution(RelationalExecutionDenialCause::WorkerFailed),
        Category::Internal,
    );

    let stopped_authorization = WorthQueryApplicationRequestQueryDenial::Admission(
        WorthQueryApplicationQueryAdmissionDenial::new(
            WorthQueryApplicationQueryAdmissionDenialKind::Authorization(
                WorthQueryOperationAuthorizationDenialKind::Stopped(Err(
                    WorthQueryProviderSessionControlStopKind::Cancelled,
                )),
            ),
            "ReadTaskDetails",
        ),
    );
    assert_category(&stopped_authorization, Category::Interrupted);
    assert!(!stopped_authorization.retryable());

    let live_authorization = WorthQueryTypedLiveRefreshDenial::AuthorizationDenied(Box::new(
        WorthQueryOperationAuthorizationDenial::new(
            WorthQueryOperationAuthorizationDenialKind::Stopped(Err(
                WorthQueryProviderSessionControlStopKind::TimedOut,
            )),
            "ReadTaskDetails",
        ),
    ));
    assert_category(&live_authorization, Category::Interrupted);
    let decode_stop = WorthQueryTypedLiveRefreshDenial::ProjectionDenied(
        WorthQueryApplicationProjectionDenialKind::ValueDecode(
            WorthQueryValueDecodeDenial::Content(RelationalContentDenial::Execution(
                RelationalExecutionDenialCause::Cancelled,
            )),
        ),
    );
    assert_category(&decode_stop, Category::Interrupted);
}

#[test]
fn refusal_reports_keep_the_original_source_and_disclose_no_subjects() {
    use std::error::Error;
    use worth_query_host::facade::primary_graph::WorthQueryOperationAuthorizationRefusalKind;
    use worth_query_host::facade::{
        application_entry::{
            WorthQueryApplicationRequestMutationDenial, WorthQueryOperationCloseDenial,
        },
        DenialClass, DiagnosticDetail, Disposition, ReportProjection, Reportable, RetryHint,
        WorthQuerySessionRunDenial, WorthQueryTypedManagedIndexRefreshDenial,
    };

    fn reportable<T: Reportable>() {}
    reportable::<WorthQueryApplicationRequestQueryDenial>();
    reportable::<WorthQueryApplicationRequestMutationDenial>();
    reportable::<WorthQueryOperationCloseDenial>();
    reportable::<WorthQueryTypedLiveRefreshDenial>();
    reportable::<WorthQueryTypedManagedIndexRefreshDenial>();
    reportable::<WorthQuerySessionRunDenial<std::convert::Infallible>>();

    let subject = "/private/authorization-input-72c3";
    let authorization = WorthQueryOperationAuthorizationDenial::new(
        WorthQueryOperationAuthorizationDenialKind::Refused(
            WorthQueryOperationAuthorizationRefusalKind::StaleAuthorization,
        ),
        subject,
    );
    let denial = WorthQueryApplicationRequestQueryDenial::CapabilityAdmission(authorization);
    let first = denial.source().unwrap();
    let authorization = first
        .downcast_ref::<WorthQueryOperationAuthorizationDenial>()
        .unwrap();
    assert_eq!(authorization.subject(), subject);
    assert!(first
        .source()
        .unwrap()
        .is::<WorthQueryOperationAuthorizationDenialKind>());
    assert_eq!(denial.denial_class(), DenialClass::Conflict);
    assert_eq!(
        denial.disposition(),
        Disposition::Retry(RetryHint::AfterBasisAdvance)
    );
    assert_eq!(
        denial
            .to_operator_report(DiagnosticDetail::Redacted)
            .chain()
            .len(),
        3
    );
    assert!(!denial.to_string().contains(subject));
    for detail in [
        DiagnosticDetail::Redacted,
        DiagnosticDetail::Standard,
        DiagnosticDetail::Forensic,
    ] {
        assert!(!denial
            .to_operator_report(detail)
            .to_canonical_json()
            .contains(subject));
    }
}
