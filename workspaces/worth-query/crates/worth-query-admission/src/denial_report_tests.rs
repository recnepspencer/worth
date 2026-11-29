use crate::authentication_event::{
    WorthQueryAuthenticationEventDenial as Denial,
    WorthQueryAuthenticationEventVerifierFailure as Verifier,
};
use std::error::Error;
use worth_execution::report::{DenialClass, DiagnosticDetail, ReportDetail, Reportable};
use worth_execution::ReportProjection;

#[test]
fn authentication_report_retains_verifier_failure() {
    let error: &dyn Reportable = &Denial::VerifierFailed(Verifier::CredentialRevoked);
    let source = error.source().unwrap().downcast_ref::<Verifier>().unwrap();
    assert_eq!(*source, Verifier::CredentialRevoked);

    let report = error.to_operator_report(DiagnosticDetail::Redacted);
    assert_eq!(report.summary(), "Operation denied.");
    assert_eq!(report.chain().len(), 1);
    assert_eq!(report.chain()[0].detail(), &ReportDetail::Withheld);
    assert!(report
        .report_code()
        .as_str()
        .starts_with("query.admission."));
    assert!(!error.to_string().contains("CredentialRevoked"));
}

#[test]
fn entropy_error_keeps_the_original_os_failure() {
    let cause = getrandom::Error::UNSUPPORTED;
    let error: &dyn Reportable = &Denial::EntropyUnavailable(cause);
    assert_eq!(
        error.source().unwrap().downcast_ref::<getrandom::Error>(),
        Some(&cause),
    );
    assert_eq!(error.denial_class(), DenialClass::Unavailable);
}

// Check the denial surface independently of which failures the runtime fixtures exercise.
const _: fn() = || {
    use crate::facade::{
        application_query::*, authenticated_principal::*, authentication_event::*, basis::*,
        convergence_epoch::*, graph_obligation::*, graph_read_access::*, resource_admission::*,
    };
    use crate::integration::{
        WorthQueryCanonicalIdentityStop, WorthQueryGraphWorkReviewAdmissionStop,
    };
    use std::convert::Infallible;
    fn assert_contract<T: Reportable + std::fmt::Display + std::error::Error>() {}
    assert_contract::<BasisIntentDenial>();
    assert_contract::<DeniedBasisCapability>();
    assert_contract::<WorthQueryApplicationQueryParameterDenial>();
    assert_contract::<WorthQueryAuthenticationAdapterAdmissionDenial>();
    assert_contract::<WorthQueryAuthenticationAdapterFailure>();
    assert_contract::<WorthQueryAuthenticationDenial>();
    assert_contract::<WorthQueryAuthenticationEventDenial>();
    assert_contract::<WorthQueryAuthenticationEventPolicyDenial>();
    assert_contract::<WorthQueryAuthenticationEventVerifierFailure>();
    assert_contract::<WorthQueryCanonicalIdentityStop<Infallible>>();
    assert_contract::<WorthQueryConvergenceAdmissionDenial>();
    assert_contract::<WorthQueryConvergenceAdmissionRejection>();
    assert_contract::<WorthQueryExecutionResourceAdmissionDenial>();
    assert_contract::<WorthQueryGraphIndexInventoryAdmissionStop<Infallible>>();
    assert_contract::<WorthQueryGraphObligationSelectionDenial>();
    assert_contract::<WorthQueryGraphProviderLookupStop<Infallible>>();
    assert_contract::<WorthQueryGraphReadOperationUnsupportedDenial>();
    assert_contract::<WorthQueryGraphReadPlanReviewDenial>();
    assert_contract::<WorthQueryGraphWorkAdmissionDenial>();
    assert_contract::<WorthQueryGraphWorkCapacityAdmissionStop<Infallible>>();
    assert_contract::<WorthQueryGraphWorkReleaseDenial>();
    assert_contract::<WorthQueryGraphWorkReviewAdmissionStop<Infallible>>();
    assert_contract::<WorthQueryParameterPreparationStop<Infallible>>();
    assert_contract::<WorthQueryRequestInterruption>();
    assert_contract::<WorthQueryValidatedExternalPrincipalDenial>();
};

#[test]
fn verifier_outages_and_defects_keep_their_operator_disposition() {
    use worth_execution::report::Disposition;

    for (cause, class, disposition) in [
        (
            Verifier::DependencyUnavailable,
            DenialClass::Unavailable,
            Disposition::Final,
        ),
        (
            Verifier::ProtocolViolation,
            DenialClass::Defect,
            Disposition::Escalate,
        ),
    ] {
        let denial = Denial::VerifierFailed(cause);
        let report = denial.to_operator_report(DiagnosticDetail::Redacted);
        assert_eq!(report.denial_class(), class);
        assert_eq!(report.disposition(), disposition);
        assert_eq!(
            denial.source().unwrap().downcast_ref::<Verifier>(),
            Some(&cause)
        );
    }
}

#[test]
fn authentication_adapter_reports_request_stops() {
    use crate::facade::authenticated_principal::{
        WorthQueryAuthenticationAdapterFailure as Failure,
        WorthQueryAuthenticationAdapterFailureKind as Kind,
    };
    use worth_execution::report::Disposition;

    for (kind, class) in [
        (Kind::Cancelled, DenialClass::Cancelled),
        (Kind::DeadlineExceeded, DenialClass::DeadlineElapsed),
    ] {
        let report = Failure::new(kind).to_operator_report(DiagnosticDetail::Redacted);
        assert_eq!(report.denial_class(), class);
        assert_eq!(report.disposition(), Disposition::Final);
    }
}

#[test]
fn graph_work_admission_reports_a_missing_persistent_index() {
    use crate::facade::graph_obligation::WorthQueryGraphWorkAdmissionDenial;
    use crate::facade::graph_read_access::WorthQueryGraphReadPlanReviewDenialKind as Kind;
    use worth_execution::report::Disposition;

    let kind = Kind::RequiredPersistentIndex;
    let denial = WorthQueryGraphWorkAdmissionDenial::GraphReadPlan(kind);
    let report = denial.to_operator_report(DiagnosticDetail::Redacted);
    assert_eq!(report.denial_class(), DenialClass::Unavailable);
    assert_eq!(report.disposition(), Disposition::Final);
    assert_eq!(denial.source().unwrap().downcast_ref::<Kind>(), Some(&kind));
}
