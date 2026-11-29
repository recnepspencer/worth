use crate::facade::{
    relational_branch_basis_kind, RelationalCommitStop, RelationalPreEffectDenial,
    WorthQueryManagedComputationCheckpointDenial as CheckpointDenial,
    WorthQueryManagedComputationInterruption as Interruption, WorthQueryProviderSessionDenialKind,
};
use worth_execution::report::{DenialClass, DiagnosticDetail, ReportDetail, Reportable};
use worth_relational::facade::branch::RelationalBranchBasisDenial;

#[test]
fn relational_basis_timeout_reaches_the_operator_as_a_deadline() {
    let kind = relational_branch_basis_kind(&RelationalBranchBasisDenial::TimedOut);
    assert_eq!(
        kind,
        WorthQueryProviderSessionDenialKind::RelationalPreEffect(
            RelationalPreEffectDenial::BranchBasisTimedOut
        ),
    );
    let error: &dyn Reportable = &RelationalCommitStop::PreEffect(kind);
    let source = error.source().unwrap();
    assert_eq!(
        source.downcast_ref::<WorthQueryProviderSessionDenialKind>(),
        Some(&kind)
    );
    assert_eq!(
        source
            .source()
            .unwrap()
            .downcast_ref::<RelationalPreEffectDenial>(),
        Some(&RelationalPreEffectDenial::BranchBasisTimedOut),
    );

    let report = error.to_operator_report(DiagnosticDetail::Redacted);
    assert_eq!(report.denial_class(), DenialClass::DeadlineElapsed);
    assert!(report
        .chain()
        .iter()
        .all(|frame| frame.detail() == &ReportDetail::Withheld));
    assert_eq!(report.chain().len(), 2);
}

#[test]
fn checkpoint_interruption_is_a_typed_source() {
    let error: &dyn Reportable = &CheckpointDenial::Interrupted(Interruption::Cancelled);
    assert_eq!(
        error.source().unwrap().downcast_ref::<Interruption>(),
        Some(&Interruption::Cancelled),
    );
    assert!(!error.to_string().contains("Interrupted("));
}

// Check the denial surface independently of which failures the runtime fixtures exercise.
const _: fn() = || {
    use crate::facade::{managed_index_denial::*, runtime_time::*, *};
    use std::convert::Infallible;
    fn assert_contract<T: Reportable + std::fmt::Display + std::error::Error>() {}
    assert_contract::<HeadCellRegistrationStop>();
    assert_contract::<QueryDispatchJournalDenial>();
    assert_contract::<RelationalCommitStop>();
    assert_contract::<RelationalPreEffectDenial>();
    assert_contract::<VerificationCapacityStop>();
    assert_contract::<WorthQueryApplicationEntityKeyDenial>();
    assert_contract::<WorthQueryApplicationOutputProjectionDenial>();
    assert_contract::<WorthQueryApplicationProjectionDenial>();
    assert_contract::<WorthQueryCapabilityCalendarDenial>();
    assert_contract::<WorthQueryEntityResolutionDenial>();
    assert_contract::<WorthQueryGeneratedOutputInvariantAdmissionDenial>();
    assert_contract::<WorthQueryKeyedEntityRefusal>();
    assert_contract::<WorthQueryManagedComputationCheckpointDenial>();
    assert_contract::<WorthQueryManagedComputationDenial<u32>>();
    assert_contract::<WorthQueryManagedComputationInterruption>();
    assert_contract::<WorthQueryManagedComputationResourceDenial>();
    assert_contract::<WorthQueryManagedIndexProviderFailure>();
    assert_contract::<WorthQueryManagedIndexProviderStop<Infallible>>();
    assert_contract::<WorthQueryManagedIndexStop>();
    assert_contract::<WorthQueryManagedIndexWorkDenial>();
    assert_contract::<WorthQueryOperationHomeRetirementDenial>();
    assert_contract::<WorthQueryPreImageRetentionDenial>();
    assert_contract::<WorthQueryProductActivationDenial>();
    assert_contract::<WorthQueryProductBranchAdmissionDenial>();
    assert_contract::<WorthQueryProductBranchAdmissionRefusalKind>();
    assert_contract::<WorthQueryProviderSessionControlStopKind>();
    assert_contract::<WorthQueryProviderSessionDenialKind>();
    assert_contract::<WorthQueryRelationPreImageDenial>();
    assert_contract::<WorthQueryRelationPreImageFailure>();
    assert_contract::<WorthQueryRuntimeTimeDenial>();
};
