use crate::facade::{
    relational_branch_basis_kind, RelationalCommitStop, RelationalPreEffectDenial,
    WorthQueryManagedComputationCheckpointDenial as CheckpointDenial,
    WorthQueryManagedComputationInterruption as Interruption, WorthQueryProviderSessionDenialKind,
};
use worth_execution::report::{DenialClass, DiagnosticDetail, ReportDetail, Reportable};
use worth_execution::ReportProjection;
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
    assert_contract::<WorthQueryAdvancementDenial>();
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

#[test]
fn entity_resolution_reports_the_native_execution_stop() {
    use crate::facade::{
        WorthQueryEntityResolutionDenial as Denial, WorthQueryEntityResolutionDenialKind as Kind,
    };
    use std::error::Error;
    use worth_execution::report::Disposition;
    use worth_relational::facade::transactions::RelationalExecutionDenialCause as Cause;

    for (cause, class, disposition) in [
        (Cause::Cancelled, DenialClass::Cancelled, Disposition::Final),
        (
            Cause::DeadlineElapsed,
            DenialClass::DeadlineElapsed,
            Disposition::Final,
        ),
        (
            Cause::WorkExhausted,
            DenialClass::Exhausted,
            Disposition::Final,
        ),
        (
            Cause::WorkerFailed,
            DenialClass::Defect,
            Disposition::Escalate,
        ),
        (
            Cause::AccountingUnavailable,
            DenialClass::Unavailable,
            Disposition::Final,
        ),
    ] {
        let denial = Denial::new(Kind::Stopped(cause), "private subject");
        let report = denial.to_operator_report(DiagnosticDetail::Redacted);
        assert_eq!(report.denial_class(), class);
        assert_eq!(report.disposition(), disposition);
        assert_eq!(
            denial.source().unwrap().downcast_ref::<Cause>(),
            Some(&cause)
        );
        assert!(!report.to_canonical_json().contains("private subject"));
    }
}

#[test]
fn entity_resolution_retains_the_keyed_refusal_and_redacts_the_key() {
    use crate::facade::{
        WorthQueryEntityResolutionDenial as Denial, WorthQueryEntityResolutionDenialKind as Kind,
        WorthQueryEntityResolutionRefusalKind as Refusal, WorthQueryKeyedEntityRefusal as Keyed,
    };
    use std::error::Error;
    use worth_execution::report::Disposition;

    let keyed = Keyed::not_found("private entity", "private field", None);
    let denial = Denial::new(Kind::Refused(Refusal::UnknownEntity), "private subject")
        .with_keyed_entity(keyed.clone());
    let report = denial.to_operator_report(DiagnosticDetail::Redacted);
    assert_eq!(report.denial_class(), DenialClass::NotFound);
    assert_eq!(report.disposition(), Disposition::Final);
    assert_eq!(
        denial.source().unwrap().downcast_ref::<Keyed>(),
        Some(&keyed)
    );
    assert_eq!(report.chain()[0].detail(), &ReportDetail::Withheld);
    assert!(!report.to_canonical_json().contains("private"));
    assert_eq!(
        Keyed::already_exists("private entity", "private field", None).denial_class(),
        DenialClass::Conflict,
    );
}

#[test]
fn relational_commit_distinguishes_execution_interruption_and_contention() {
    use worth_execution::{
        report::{Disposition, RetryHint},
        MapKernelStop,
    };
    use worth_relational::facade::{
        mvcc::{
            CompanionPreflightStop, RelationalInterruptionBoundary, RelationalInterruptionEvent,
            RelationalPublicationDeferred,
        },
        transactions::{
            CommitExecutionDenial, CommitExecutionDenialKind,
            RelationalExecutionDenialCause as Cause,
        },
    };

    let interruption = RelationalInterruptionEvent::from_request_stop(
        MapKernelStop::DeadlineElapsed,
        RelationalInterruptionBoundary::PublicationPreflight,
    )
    .unwrap();
    for (denial, class, disposition) in [
        (
            RelationalCommitStop::Execution(CommitExecutionDenial {
                kind: CommitExecutionDenialKind::Cause(Cause::WorkExhausted),
                partition_identity: Some(42),
            }),
            DenialClass::Exhausted,
            Disposition::Final,
        ),
        (
            RelationalCommitStop::Interrupted(interruption),
            DenialClass::DeadlineElapsed,
            Disposition::Final,
        ),
        (
            RelationalCommitStop::Deferred(RelationalPublicationDeferred::CompanionPreflight(
                CompanionPreflightStop::Execution(Cause::Cancelled),
            )),
            DenialClass::Cancelled,
            Disposition::Final,
        ),
        (
            RelationalCommitStop::Deferred(
                RelationalPublicationDeferred::PatchPositionReservationContended,
            ),
            DenialClass::Conflict,
            Disposition::Retry(RetryHint::AfterBackoff),
        ),
    ] {
        let report = denial.to_operator_report(DiagnosticDetail::Redacted);
        assert_eq!(report.denial_class(), class);
        assert_eq!(report.disposition(), disposition);
    }
}

#[test]
fn execution_resource_report_metadata_survives_computation_and_session_wrappers() {
    use crate::computation_denial::{
        WorthQueryManagedComputationDenial as Managed,
        WorthQueryManagedComputationResourceDenial as Resource,
    };
    use worth_execution::report::Disposition;

    let cause = Resource::WorkExhausted;
    let checkpoint = CheckpointDenial::Resource(cause);
    let managed = Managed::<std::convert::Infallible>::Resource(cause);
    let session = WorthQueryProviderSessionDenialKind::ExecutionResource {
        denial: cause,
        partition_identity: Some(42),
        policy_ancestor: None,
    };
    for denial in [&checkpoint as &dyn Reportable, &managed, &session] {
        assert_eq!(denial.denial_class(), DenialClass::Exhausted);
        assert_eq!(denial.disposition(), Disposition::Final);
        assert_eq!(
            denial.source().unwrap().downcast_ref::<Resource>(),
            Some(&cause)
        );
    }
}

#[test]
fn managed_index_material_storage_retains_the_native_execution_cause() {
    use crate::managed_index_denial::WorthQueryManagedIndexStop;
    use std::error::Error;
    use worth_relational::facade::transactions::RelationalExecutionDenialCause;

    let cause = RelationalExecutionDenialCause::AllocationFailed;
    let denial = WorthQueryManagedIndexStop::MaterialStorage(cause);
    assert_eq!(
        denial.source().and_then(|source| source.downcast_ref()),
        Some(&cause)
    );
}
