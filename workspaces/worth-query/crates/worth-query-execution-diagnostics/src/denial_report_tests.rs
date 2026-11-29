use crate::causal_inspection::{CausalInspectionConstructionStop, CausalInspectionPlanError};
use crate::evidence_identity::{
    WorthQueryEvidenceIdentityDerivationDenial, WorthQueryEvidenceScope,
};
use worth_foundational::facade::CanonicalDigestDerivationDenial;
use worth_query_admission::integration::denial_report::report::{
    DiagnosticDetail, ReportDetail, Reportable,
};

#[test]
fn planning_report_keeps_the_failed_diagnostic_construction() {
    let error: &dyn Reportable = &CausalInspectionPlanError::Construction(
        CausalInspectionConstructionStop::Digest(WorthQueryEvidenceIdentityDerivationDenial {
            scope: WorthQueryEvidenceScope::CausalObservationAnchor,
            cause: CanonicalDigestDerivationDenial::LengthOverflow,
        }),
    );
    let source = error.source().unwrap();
    assert!(source.is::<CausalInspectionConstructionStop>());
    let digest = source
        .source()
        .unwrap()
        .downcast_ref::<WorthQueryEvidenceIdentityDerivationDenial>()
        .unwrap();
    assert_eq!(
        std::error::Error::source(digest)
            .and_then(|cause| cause.downcast_ref::<CanonicalDigestDerivationDenial>()),
        Some(&CanonicalDigestDerivationDenial::LengthOverflow)
    );

    let report = error.to_operator_report(DiagnosticDetail::Redacted);
    assert_eq!(report.summary(), "Operation denied.");
    assert_eq!(report.chain().len(), 3);
    assert!(report
        .chain()
        .iter()
        .all(|frame| frame.detail() == &ReportDetail::Withheld));
    assert!(!error.to_string().contains("CausalObservationAnchor"));
}

// Check the denial surface independently of which failures the runtime fixtures exercise.
const _: fn() = || {
    use crate::causal_inspection::*;
    use crate::evidence_identity::*;
    fn assert_contract<T: Reportable + std::fmt::Display + std::error::Error>() {}
    assert_contract::<CausalEvidenceReferenceIndexError>();
    assert_contract::<CausalEvidenceReferenceResolutionDenial>();
    assert_contract::<CausalInspectionBridgeConstructionDenial>();
    assert_contract::<CausalInspectionConstructionStop>();
    assert_contract::<CausalInspectionMaterializationError>();
    assert_contract::<CausalInspectionPlanError>();
    assert_contract::<CausalInspectionRequestError>();
    assert_contract::<CausalObservationAnchorError>();
    assert_contract::<WorthQueryEvidenceIdentityComparisonError>();
    assert_contract::<WorthQueryEvidenceIdentityDerivationDenial>();
};
