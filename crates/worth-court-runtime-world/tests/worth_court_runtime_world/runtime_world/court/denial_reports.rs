use std::{error::Error, fmt::Display, rc::Rc, sync::Arc};

use worth_execution::report::{
    DenialClass, DiagnosticDetail, Disposition, ReportDetail, ReportProjection, Reportable,
    RetryHint,
};
use worth_execution::{ExecutionRequestArrayDenial, MapKernelStop, WorkCeilingDenial};
use worth_relational::facade::mvcc::{
    RelationalPublicationDenial, RelationalPublicationReadDependencyDenial,
};
use worth_runtime_world::facade::*;

#[test]
fn public_world_failures_support_standard_error_reporting() {
    fn assert_reportable<T: Reportable + Display + Error>() {}

    assert_reportable::<CompositeAncestorSelectionDenial>();
    assert_reportable::<CompositeHistoryCatalogDenial>();
    assert_reportable::<ConsumedPublicationRetirementDenial>();
    assert_reportable::<CurrentProductReadDependencyDenial>();
    assert_reportable::<HistoricalReadDenial>();
    assert_reportable::<HistoryReclamationDenial>();
    assert_reportable::<NoEffectCause>();
    assert_reportable::<NoEffectCompositePublication>();
    assert_reportable::<NoEffectRuntimeWorldBootstrap>();
    assert_reportable::<PerformedPublicationRecoveryDenial>();
    assert_reportable::<ProductBranchAncestorSelectionDenial>();
    assert_reportable::<ProductBranchCurrentnessDenial>();
    assert_reportable::<ProductBranchCurrentnessFailure<()>>();
    assert_reportable::<ProductBranchInventoryDenial>();
    assert_reportable::<ProductBranchNameDenial>();
    assert_reportable::<ProductBranchObservationMismatch>();
    assert_reportable::<ProductBranchReferenceReadmissionDenial>();
    assert_reportable::<ProductExactHistoryDenial>();
    assert_reportable::<ProductRootAdoptionDenial>();
    assert_reportable::<ProductUnpublishedCause>();
    assert_reportable::<ProductUnpublishedOwnerEffects>();
    assert_reportable::<RefusedWorldRootReadmission>();
    assert_reportable::<RetainedBasisTokenDecodeError>();
    assert_reportable::<RetentionObligationDenial>();
    assert_reportable::<RetentionPortDenial>();
    assert_reportable::<RetentionTransferDenial>();
    assert_reportable::<RuntimeWorldAuthoredSignalAttachmentDenial>();
    assert_reportable::<RuntimeWorldBootstrapNoEffectCause>();
    assert_reportable::<RuntimeWorldBranchAdmissionDenial>();
    assert_reportable::<RuntimeWorldBranchCreationNoEffect>();
    assert_reportable::<RuntimeWorldBranchRetirementDenial>();
    assert_reportable::<RuntimeWorldBudgetDenial>();
    assert_reportable::<RuntimeWorldBuildDenial>();
    assert_reportable::<RuntimeWorldCloseDenial>();
    assert_reportable::<RuntimeWorldHomeRetirementDenial>();
    assert_reportable::<RuntimeWorldIdentityExhaustion>();
    assert_reportable::<RuntimeWorldOwnedAsyncManagedRevalidationDenial>();
    assert_reportable::<RuntimeWorldOwnedAsyncRequestAdmissionDenial>();
    assert_reportable::<RuntimeWorldOwnerUnavailable>();
    assert_reportable::<RuntimeWorldRecoveryDenial>();
    assert_reportable::<RuntimeWorldRecoveryRequestDenial>();
    assert_reportable::<RuntimeWorldRetainedBranchAdmissionDenial>();
    assert_reportable::<RuntimeWorldResultSnapshotCleanupDenial>();
    assert_reportable::<RuntimeWorldRetentionInspectionDenial>();
    assert_reportable::<RuntimeWorldSettledRelationalAdoptionDenial>();
    assert_reportable::<RuntimeWorldUnpublishedConditionalDefinition>();
    assert_reportable::<WorldCheckpointOriginRetirementDenial>();
    assert_reportable::<WorldDurableBootstrapRefusal>();
    assert_reportable::<WorldDurableFrameDenial>();
    assert_reportable::<WorldDurableMediumDenial>();
    assert_reportable::<WorldDurablePublicationDenial>();
    assert_reportable::<WorldHomeProgramBindingDenial>();
    assert_reportable::<WorldHomeTransitionEffectDenial>();
    assert_reportable::<WorldHomeTransitionOpenResumeDenial>();
    assert_reportable::<WorldHomeTransitionOpenResumeRefused>();
    assert_reportable::<WorldHomeTransitionReservationRefusal>();
    assert_reportable::<WorldHomeTransitionUnopenedDenial>();
    assert_reportable::<WorldNativePreparationDenial>();
    assert_reportable::<WorldNativePreparationRefusal>();
    assert_reportable::<WorldOpenAttemptRefusal>();
    assert_reportable::<WorldOriginalObservationDenial>();
    assert_reportable::<WorldReadmissionDenial>();
    assert_reportable::<WorldReadmittedPublicationDenial>();
    assert_reportable::<WorldRecoveredContinuationDenial>();
    assert_reportable::<WorldSignalForkPreparationDenial>();
    assert_reportable::<WorldSignalLegDenial>();

    // The facade also re-exports the Signal-owned error.
    assert_reportable::<SignalError>();

    // All concrete service-denial arguments used by World and its consumers.
    assert_reportable::<RuntimeWorldServiceDenial<CompositeHistoryCatalogDenial>>();
    assert_reportable::<RuntimeWorldServiceDenial<PerformedPublicationRecoveryDenial>>();
    assert_reportable::<RuntimeWorldServiceDenial<ProductBranchAncestorSelectionDenial>>();
    assert_reportable::<RuntimeWorldServiceDenial<ProductBranchInventoryDenial>>();
    assert_reportable::<RuntimeWorldServiceDenial<ProductBranchReferenceReadmissionDenial>>();
    assert_reportable::<RuntimeWorldServiceDenial<ProductExactHistoryDenial>>();
    assert_reportable::<RuntimeWorldServiceDenial<RuntimeWorldBranchAdmissionDenial>>();
    assert_reportable::<RuntimeWorldServiceDenial<RuntimeWorldBranchRetirementDenial>>();
    assert_reportable::<RuntimeWorldServiceDenial<RuntimeWorldCloseDenial>>();
    assert_reportable::<RuntimeWorldServiceDenial<RuntimeWorldRecoveryDenial>>();
    assert_reportable::<RuntimeWorldServiceDenial<RuntimeWorldRetentionInspectionDenial>>();
    assert_reportable::<RuntimeWorldServiceDenial<WorldReadmissionDenial>>();
    assert_reportable::<RuntimeWorldServiceDenial<WorldReadmittedPublicationDenial>>();
}

#[test]
fn close_and_durable_reports_distinguish_retries_from_terminal_outcomes() {
    use DenialClass::*;
    use Disposition::*;
    use RetryHint::*;

    let cases: &[(&dyn Reportable, DenialClass, Disposition)] = &[
        (
            &RuntimeWorldCloseDenial::Busy,
            Conflict,
            Retry(AfterBackoff),
        ),
        (&RuntimeWorldCloseDenial::AlreadyClosed, Conflict, Final),
        (
            &RuntimeWorldCloseDenial::Stopped(MapKernelStop::Cancelled),
            Cancelled,
            Final,
        ),
        (
            &RuntimeWorldCloseDenial::Stopped(MapKernelStop::DeadlineElapsed),
            DeadlineElapsed,
            Final,
        ),
        (
            &WorldDurableMediumDenial::PublicationUnresolved,
            Indeterminate,
            Escalate,
        ),
        (
            &WorldDurableMediumDenial::Frame(WorldDurableFrameDenial::DigestMismatch),
            Defect,
            Escalate,
        ),
        (
            &CompositeAncestorSelectionDenial::SelectionLimitReached,
            Exhausted,
            Final,
        ),
        (
            &NoEffectCause::StaleExpectedProductHead,
            Conflict,
            Retry(AfterBasisAdvance),
        ),
        (&ProductBranchNameDenial::Empty, InvalidInput, CorrectInput),
        (
            &ProductUnpublishedCause::SettlementPending,
            Conflict,
            Retry(AfterBackoff),
        ),
    ];

    for &(denial, expected_class, expected_disposition) in cases {
        let redacted = denial.to_operator_report(DiagnosticDetail::Redacted);
        assert_eq!(redacted.denial_class(), expected_class);
        assert_eq!(redacted.disposition(), expected_disposition);
        assert_eq!(redacted.summary(), "Operation denied.");
        let standard = denial.to_operator_report(DiagnosticDetail::Standard);
        assert!(!standard.summary().is_empty());
        assert_eq!(denial.to_string(), standard.summary());
    }
}

#[test]
fn storage_text_is_withheld_at_every_disclosure_level() {
    const PAYLOAD: &str = "/private/tenant_wq7/entity_wq7 token_wq7";
    let denial = RuntimeWorldServiceDenial::Denied(WorldReadmissionDenial::Medium(
        WorldDurableMediumDenial::Storage(PAYLOAD.to_owned()),
    ));

    for level in [
        DiagnosticDetail::Redacted,
        DiagnosticDetail::Standard,
        DiagnosticDetail::Forensic,
    ] {
        let report = denial.to_operator_report(level);
        assert_eq!(report.denial_class(), DenialClass::ExternalEffect);
        assert_eq!(report.disposition(), Disposition::Escalate);
        assert_eq!(report.chain().len(), 2);
        let json = report.to_canonical_json();
        for fragment in ["/private/", "tenant_wq7", "entity_wq7", "token_wq7"] {
            assert!(!json.contains(fragment));
            assert!(!denial.to_string().contains(fragment));
            assert!(!denial
                .source()
                .unwrap()
                .source()
                .unwrap()
                .to_string()
                .contains(fragment));
        }
    }
}

#[test]
fn relational_publication_chains_borrow_the_original_shared_denial() {
    let native = Arc::new(RelationalPublicationDenial::CurrentReadDependency(
        RelationalPublicationReadDependencyDenial::NotCurrent,
    ));
    let denial = NoEffectCause::RelationalDenied(Arc::clone(&native));
    let source = denial
        .source()
        .unwrap()
        .downcast_ref::<RelationalPublicationDenial>()
        .unwrap();
    assert!(std::ptr::eq(source, Arc::as_ref(&native)));
    assert!(source
        .source()
        .unwrap()
        .is::<RelationalPublicationReadDependencyDenial>());
    assert_eq!(
        denial
            .to_operator_report(DiagnosticDetail::Standard)
            .chain()
            .len(),
        2
    );
}

#[test]
fn durable_backing_chains_preserve_the_execution_request_stop() {
    let denial = RuntimeWorldServiceDenial::Denied(WorldReadmissionDenial::Medium(
        WorldDurableMediumDenial::Backing(ExecutionRequestArrayDenial::Request(
            WorkCeilingDenial::Stopped(MapKernelStop::DeadlineElapsed),
        )),
    ));
    let readmission = denial
        .source()
        .unwrap()
        .downcast_ref::<WorldReadmissionDenial>()
        .unwrap();
    let medium = readmission
        .source()
        .unwrap()
        .downcast_ref::<WorldDurableMediumDenial>()
        .unwrap();
    let request = medium
        .source()
        .unwrap()
        .downcast_ref::<WorkCeilingDenial>()
        .unwrap();
    assert_eq!(
        request.source().unwrap().downcast_ref::<MapKernelStop>(),
        Some(&MapKernelStop::DeadlineElapsed)
    );
    let report = denial.to_operator_report(DiagnosticDetail::Redacted);
    assert_eq!(report.denial_class(), DenialClass::DeadlineElapsed);
    assert_eq!(report.chain().len(), 4);
    assert!(report
        .chain()
        .iter()
        .all(|frame| frame.detail() == &ReportDetail::Withheld));
}

#[test]
fn durable_and_historical_codec_errors_remain_typed_sources() {
    let durable = WorldDurableMediumDenial::Frame(WorldDurableFrameDenial::DigestMismatch);
    assert_eq!(
        durable
            .source()
            .unwrap()
            .downcast_ref::<WorldDurableFrameDenial>(),
        Some(&WorldDurableFrameDenial::DigestMismatch),
    );

    let malformed = HistoricalReadDenial::from(RetainedBasisTokenDecodeError::InvalidPrefix);
    assert_eq!(
        malformed
            .source()
            .unwrap()
            .downcast_ref::<RetainedBasisTokenDecodeError>(),
        Some(&RetainedBasisTokenDecodeError::InvalidPrefix),
    );
}

#[test]
fn currentness_diagnostics_leave_thread_local_custody_with_the_caller() {
    let custody = Rc::new("entity_wq7");
    let failure = ProductBranchCurrentnessFailure::AdmissionDenied {
        denial: RuntimeWorldServiceDenial::Denied(RuntimeWorldBranchAdmissionDenial::ForeignOwner),
        argument: Rc::clone(&custody),
    };
    let error: &dyn Error = &failure;
    assert!(error
        .source()
        .unwrap()
        .is::<RuntimeWorldServiceDenial<RuntimeWorldBranchAdmissionDenial>>());
    let diagnostic = failure.diagnostic();
    let ProductBranchCurrentnessFailure::AdmissionDenied { argument, .. } = failure else {
        unreachable!();
    };
    assert!(Rc::ptr_eq(&argument, &custody));
    let report = diagnostic.to_operator_report(DiagnosticDetail::Forensic);
    assert_eq!(report.denial_class(), DenialClass::Authorization);
    assert_eq!(report.disposition(), Disposition::Reauthorize);
    assert!(!report.to_canonical_json().contains("entity_wq7"));
}

#[test]
fn bridge_baseline_refusal_preserves_the_execution_error_under_its_vocabulary() {
    use worth_runtime_bridge::facade::RuntimeWorldBaselineRefusal;

    let refusal =
        WorldDurableBootstrapRefusal::BridgeBaseline(RuntimeWorldBaselineRefusal::Request(
            WorkCeilingDenial::Stopped(MapKernelStop::WorkCeiling),
        ));
    let cause = refusal
        .source()
        .unwrap()
        .downcast_ref::<WorkCeilingDenial>()
        .unwrap();
    assert_eq!(
        cause.source().unwrap().downcast_ref::<MapKernelStop>(),
        Some(&MapKernelStop::WorkCeiling)
    );
    let report = refusal.to_operator_report(DiagnosticDetail::Standard);
    assert_eq!(report.denial_class(), DenialClass::Exhausted);
    assert_eq!(report.disposition(), Disposition::Final);
}

#[test]
fn signal_readmission_preserves_the_execution_error_under_its_vocabulary() {
    use worth_signal::facade::durability::SignalOwnerReadmissionDenial;

    let denial = WorldReadmissionDenial::SignalDiscovery(Box::new(
        SignalOwnerReadmissionDenial::Request(WorkCeilingDenial::Stopped(MapKernelStop::Cancelled)),
    ));
    assert!(denial.source().unwrap().is::<WorkCeilingDenial>());
    let report = denial.to_operator_report(DiagnosticDetail::Standard);
    assert_eq!(report.denial_class(), DenialClass::Cancelled);
    assert_eq!(report.disposition(), Disposition::Final);
}

mod nested_posture;
