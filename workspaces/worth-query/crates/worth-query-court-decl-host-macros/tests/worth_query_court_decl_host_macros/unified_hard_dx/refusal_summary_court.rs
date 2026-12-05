//! End-user refusal summaries: category, retry hint and a sentence free of
//! Rust `Debug` structure, across the facade's primary refusal families.
use worth_query_host::facade::{
    application_contribution::{
        WorthQueryAdvancementDenial, WorthQueryManagedComputationInterruption,
    },
    application_entry::{
        WorthQueryApplicationRequestQueryDenial, WorthQueryTerminalSourceEvidence,
    },
    primary_graph::{
        WorthQueryApplicationIdempotencyResolution as Resolution,
        WorthQueryApplicationQueryAdmissionDenial, WorthQueryOperationBodyDenial,
    },
    shared_access::{AuthorizationRefusalReason, SharedAccessDenial},
    WorthQueryHomeProgramTransitionDenial, WorthQueryHomeRetirementStop,
    WorthQueryPreviewDiscardDenial, WorthQueryRefusalCategory as Category,
    WorthQuerySessionRunDenial, WorthQueryTypedLiveRefreshDenial, WorthQueryUserFacingRefusal,
};

use super::actions::SetTaskState;
use super::schema::DaymarkSchema;

/// Rejects internal Rust structure a `Debug` dump would put in a UI banner.
pub(super) fn assert_readable(message: &str) {
    assert!(
        message.len() > 12,
        "too short to explain anything: {message:?}"
    );
    assert!(
        message.starts_with(|c: char| c.is_ascii_uppercase()),
        "{message:?}"
    );
    assert!(message.ends_with('.'), "{message:?}");
    for token in [
        "::",
        "{ ",
        " }",
        "Relational(",
        "AdmissionImage(",
        "Worth",
        "Denial",
        "_",
    ] {
        assert!(
            !message.contains(token),
            "{token:?} leaked into {message:?}"
        );
    }
    let leaked_variant = message
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '(')
        .any(|word| word.ends_with('(') && word.starts_with(|c: char| c.is_ascii_uppercase()));
    assert!(
        !leaked_variant,
        "a variant constructor leaked into {message:?}"
    );
}

fn assert_summary(refusal: &dyn WorthQueryUserFacingRefusal, category: Category, retryable: bool) {
    let summary = refusal.user_summary();
    assert_eq!(summary.category(), category, "{:?}", summary.user_message());
    assert_eq!(
        refusal.retryable(),
        retryable,
        "{:?}",
        summary.user_message()
    );
    assert_eq!(refusal.user_message(), summary.user_message());
    assert_eq!(summary.to_string(), summary.user_message());
    assert_readable(summary.user_message());
}

#[test]
fn every_primary_refusal_family_explains_itself_without_debug_structure() {
    let rule = WorthQueryOperationBodyDenial::DeclaredRequirementUnmet {
        identity: "daymark.unified.task.open-only".to_owned(),
    };
    let handler_stop = WorthQuerySessionRunDenial::DomainDenied(Box::new(rule));
    let cases: [(&dyn WorthQueryUserFacingRefusal, Category, bool); 10] = [
        (&handler_stop, Category::Validation, false),
        (
            &SharedAccessDenial::AuthorizationRefused(AuthorizationRefusalReason::CapabilityDenied),
            Category::PermissionDenied,
            false,
        ),
        (
            &WorthQueryTypedLiveRefreshDenial::StalePrincipal,
            Category::PermissionDenied,
            false,
        ),
        (
            &WorthQueryTypedLiveRefreshDenial::StaleScope,
            Category::NotFound,
            false,
        ),
        (
            &WorthQueryHomeProgramTransitionDenial::DirectoryRequired,
            Category::Unsupported,
            false,
        ),
        (
            &WorthQueryTypedLiveRefreshDenial::ResultLimitExceeded,
            Category::Capacity,
            false,
        ),
        (
            &WorthQueryAdvancementDenial::Interrupted(
                WorthQueryManagedComputationInterruption::DeadlineExceeded,
            ),
            Category::Interrupted,
            false,
        ),
        (
            &WorthQueryHomeRetirementStop::Close {
                phase: worth_query_host::facade::WorthQueryApplicationHomeClosePhase::WorldAdmission,
                cause: worth_query_host::facade::WorthQueryHomeRetirementDenialCause::World(
                    std::sync::Arc::new(worth_query_host::facade::ApplicationHomeCloseDenial::WorldCompositionRetained),
                ),
            },
            Category::Unavailable,
            true,
        ),
        (
            &WorthQueryPreviewDiscardDenial::ActiveBranchProtected,
            Category::Validation,
            false,
        ),
        (
            &WorthQueryAdvancementDenial::Panicked,
            Category::Internal,
            false,
        ),
    ];
    for (refusal, category, retryable) in cases {
        assert_summary(refusal, category, retryable);
    }
    // Read and keyed refusals classify by their own kind, not their wrapper.
    use worth_query_host::facade::primary_graph::WorthQueryApplicationQueryAdmissionDenialKind as Kind;
    let admission = |kind| {
        WorthQueryApplicationRequestQueryDenial::Admission(
            WorthQueryApplicationQueryAdmissionDenial::new(kind, "ReadTaskDetails"),
        )
    };
    let keyed = |resolution| {
        WorthQueryTerminalSourceEvidence::<DaymarkSchema, SetTaskState>::Keyed(resolution)
    };
    let classified: [(Box<dyn WorthQueryUserFacingRefusal>, Category, bool); 6] = [
        (
            Box::new(admission(Kind::Cancelled)),
            Category::Interrupted,
            false,
        ),
        (
            Box::new(admission(Kind::StalePrincipal)),
            Category::PermissionDenied,
            true,
        ),
        (
            Box::new(admission(Kind::StaleScope)),
            Category::NotFound,
            true,
        ),
        (
            Box::new(admission(Kind::BasisUnavailable)),
            Category::Unavailable,
            true,
        ),
        (
            Box::new(keyed(Resolution::IntentDrift)),
            Category::Conflict,
            false,
        ),
        (
            Box::new(keyed(Resolution::Unseen)),
            Category::Unavailable,
            false,
        ),
    ];
    for (refusal, category, retryable) in &classified {
        assert_summary(refusal.as_ref(), *category, *retryable);
    }
}

#[test]
fn output_demand_refusals_keep_the_complete_owner_report() {
    use worth_query_host::facade::{
        application_entry::WorthQueryApplicationOutputDemandDenial as Request,
        primary_graph::{
            QueryObligationDenial, WorthQueryOutputDemandDenial as Demand,
            WorthQueryOutputDemandDenialKind as Kind,
        },
        DiagnosticDetail, ReportProjection, RetryHint,
    };

    for (kind, category, retry) in [
        (
            Kind::PublicationStale,
            Category::Conflict,
            Some(RetryHint::AfterBasisAdvance),
        ),
        (
            Kind::CurrentControlBusy,
            Category::Unavailable,
            Some(RetryHint::AfterBackoff),
        ),
        (Kind::WorkBudgetExceeded, Category::Capacity, None),
        (Kind::TimedOut, Category::Interrupted, None),
        (Kind::ForeignDemand, Category::PermissionDenied, None),
        (
            Kind::ObligationPublication(QueryObligationDenial::PublicationUnresolved),
            Category::Internal,
            None,
        ),
    ] {
        let denial = Demand::new(kind, "private output subject");
        let summary = denial.user_summary();
        let report = denial.to_operator_report(DiagnosticDetail::Redacted);
        assert_eq!(summary.code(), Some("query.output_demand"));
        assert_eq!(summary.category(), category);
        assert_eq!(summary.retry_hint(), retry);
        assert_eq!(summary.operator_report(), Some(&report));
        assert_readable(summary.user_message());
        assert!(!summary.user_message().contains("private output subject"));

        let request = Request::Demand(denial);
        let wrapped = request.user_summary();
        assert_eq!(wrapped.code(), Some("query.request.output_demand"));
        assert_eq!(wrapped.category(), category);
        assert_eq!(wrapped.retry_hint(), retry);
        assert_eq!(wrapped.user_message(), summary.user_message());
        assert_eq!(
            wrapped.operator_report(),
            Some(&request.to_operator_report(DiagnosticDetail::Redacted))
        );
    }
}
