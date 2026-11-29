use crate::domain_computation::execution_runtime::product_world::WorthQueryProductBranchCreationDenial;
use crate::domain_computation::{WorthQueryGraphCompletionDenial, WorthQueryGraphProviderFailure};
use worth_execution::report::{DenialClass, DiagnosticDetail, ReportDetail, Reportable};
use worth_execution::{MapKernelStop, WorkCeilingDenial};
use worth_runtime_world::facade::{RuntimeWorldBranchAdmissionDenial, RuntimeWorldServiceDenial};

#[test]
fn world_branch_denial_keeps_both_owner_frames() {
    let error: &dyn Reportable = &WorthQueryProductBranchCreationDenial::World(
        RuntimeWorldServiceDenial::Denied(RuntimeWorldBranchAdmissionDenial::ForeignOwner),
    );
    let source = error.source().unwrap();
    assert!(source.is::<RuntimeWorldServiceDenial<RuntimeWorldBranchAdmissionDenial>>());
    assert_eq!(
        source
            .source()
            .unwrap()
            .downcast_ref::<RuntimeWorldBranchAdmissionDenial>(),
        Some(&RuntimeWorldBranchAdmissionDenial::ForeignOwner),
    );
    let report = error.to_operator_report(DiagnosticDetail::Redacted);
    assert_eq!(report.chain().len(), 2);
    assert!(report
        .chain()
        .iter()
        .all(|frame| frame.detail() == &ReportDetail::Withheld));
}

#[test]
fn branch_coordination_funding_keeps_the_original_request_stop() {
    let error: &dyn Reportable = &WorthQueryProductBranchCreationDenial::CoordinationFunding(
        WorkCeilingDenial::Stopped(MapKernelStop::Cancelled),
    );
    let source = error.source().unwrap();
    assert!(source.is::<WorkCeilingDenial>());
    assert_eq!(
        source.source().unwrap().downcast_ref::<MapKernelStop>(),
        Some(&MapKernelStop::Cancelled),
    );
    let report = error.to_operator_report(DiagnosticDetail::Redacted);
    assert_eq!(report.chain().len(), 2);
    assert_eq!(report.denial_class(), DenialClass::Cancelled);
}

#[test]
fn graph_completion_report_preserves_provider_failure_without_its_text() {
    let error: &dyn Reportable = &WorthQueryGraphCompletionDenial::Stream(
        WorthQueryGraphProviderFailure::new("private provider receipt"),
    );
    let provider = error
        .source()
        .unwrap()
        .downcast_ref::<WorthQueryGraphProviderFailure>()
        .unwrap();
    assert_eq!(provider.detail(), "private provider receipt");
    let report = error.to_operator_report(DiagnosticDetail::Redacted);
    assert_eq!(report.chain().len(), 1);
    assert!(!report
        .to_canonical_json()
        .contains("private provider receipt"));
    assert!(!error.to_string().contains("private provider receipt"));
}

// Check the denial surface independently of which failures the runtime fixtures exercise.
const _: fn() = || {
    use crate::facade::{
        artifact_owner::*, basis::*, basis_identities::*, convergence_epoch::*,
        domain_evidence_binding::*, execution_runtime::product_world::*, managed_run::*,
        operation_binding::*, ports::*, provider_session::*, request_execution::advancement::*,
    };
    fn assert_contract<T: Reportable + std::fmt::Display + std::error::Error>() {}
    assert_contract::<GraphStartCause>();
    assert_contract::<GraphStartDenial<WorthQueryWorkflowGraphExecutionStartFailureKind>>();
    assert_contract::<OpaquePrerequisiteDenial>();
    assert_contract::<RuntimeHomeRetirementDenial>();
    assert_contract::<WorthQueryAdvancementDenial>();
    assert_contract::<WorthQueryApplicationBasisRegistrationDenial>();
    assert_contract::<WorthQueryArtifactDenial>();
    assert_contract::<WorthQueryArtifactNativeAccessDenial>();
    assert_contract::<WorthQueryArtifactProductionGenerationAbortFailure>();
    assert_contract::<WorthQueryArtifactProviderAccessDenial>();
    assert_contract::<WorthQueryArtifactReplacementStop>();
    assert_contract::<WorthQueryConvergenceDomainEvidenceBindingDenial>();
    assert_contract::<WorthQueryConvergenceDomainFailure>();
    assert_contract::<WorthQueryConvergenceDomainInvocationFailure>();
    assert_contract::<WorthQueryConvergenceEpochDenial>();
    assert_contract::<WorthQueryDecisionReadSetFailure>();
    assert_contract::<WorthQueryDurableStateAdmissionDenial>();
    assert_contract::<crate::facade::execution_runtime::WorthQueryExecutionInstallationCommitDenial>(
    );
    assert_contract::<WorthQueryExecutionOperationBindingDenial>();
    assert_contract::<WorthQueryGraphCallBindingDenial>();
    assert_contract::<WorthQueryGraphCompletionDenial>();
    assert_contract::<WorthQueryGraphProviderFailure>();
    assert_contract::<WorthQueryGraphProviderStepDenial>();
    assert_contract::<WorthQueryGraphReadRowConstructionDenial>();
    assert_contract::<WorthQueryGraphReceiptAdmissionDenial>();
    assert_contract::<WorthQueryInspectionReadTerminalDenial>();
    assert_contract::<WorthQueryInvariantExecutionFailure>();
    assert_contract::<WorthQueryInvariantRefusalDecodeDenial>();
    assert_contract::<WorthQueryManagedGraphReadDenial>();
    assert_contract::<WorthQueryManagedGraphWorkSessionStartDenial>();
    assert_contract::<WorthQueryManagedIndexSessionDenial>();
    assert_contract::<WorthQueryManagedRunDenial>();
    assert_contract::<WorthQueryManagedSafePointFailure>();
    assert_contract::<WorthQueryManagedStepContractDenial>();
    assert_contract::<WorthQueryPerformedRelationalProductChangeDeliveryDenial>();
    assert_contract::<WorthQueryProductBranchCloseDenial>();
    assert_contract::<WorthQueryProductBranchCreateError>();
    assert_contract::<WorthQueryProductBranchCreationDenial>();
    assert_contract::<WorthQueryProductBranchCreationRecoveryFailure>();
    assert_contract::<WorthQueryProductBranchCreationRecoveryReleaseFailure>();
    assert_contract::<WorthQueryProductBranchOwnerCleanupDenial>();
    assert_contract::<WorthQueryProductBranchOwnerCleanupFailure>();
    assert_contract::<WorthQueryProductBranchRecoveryDenial>();
    assert_contract::<WorthQueryProductRuntimeInstallationDenial>();
    assert_contract::<WorthQueryProviderCheckpointRetentionFailure>();
    assert_contract::<WorthQueryProviderSessionCommitControlStopped>();
    assert_contract::<WorthQueryProviderSessionCommitDeferred>();
    assert_contract::<WorthQueryProviderSessionFailure>();
    assert_contract::<WorthQueryProviderSessionGrantControlDenial>();
    assert_contract::<WorthQueryProvisionalFailure>();
    assert_contract::<WorthQueryRelationalSourceInstallationDenial>();
};
