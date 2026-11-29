use crate::domain_computation::execution_runtime::product_world::WorthQueryProductBranchCreationDenial;
use crate::domain_computation::{WorthQueryGraphCompletionDenial, WorthQueryGraphProviderFailure};
use worth_execution::report::{DenialClass, DiagnosticDetail, ReportDetail, Reportable};
use worth_execution::ReportProjection;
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

#[test]
fn bridge_basis_refusal_retains_the_exact_relational_branch() {
    use crate::basis::WorthQueryProductBranchAdmissionDenial as Admission;
    use worth_query_execution_contracts::facade::WorthQueryBridgeBasisRefusal;
    use worth_relational::facade::{branch::RelationalBranchBasisDenial, history::BranchId};

    let original = RelationalBranchBasisDenial::DeletingBranch(BranchId("private-branch".into()));
    let denial = Admission::bridge_basis_refused(original.clone());
    assert!(denial.is_transient());
    let error: &dyn Reportable = &denial;
    let cause = error
        .source()
        .and_then(|source| source.downcast_ref::<WorthQueryBridgeBasisRefusal>())
        .unwrap();
    assert_eq!(cause.relational_denial(), &original);
    assert_eq!(
        std::error::Error::source(cause).and_then(|source| source.downcast_ref()),
        Some(&original),
    );
    assert!(!error.to_string().contains("private-branch"));
    let report = error.to_operator_report(DiagnosticDetail::Redacted);
    assert_eq!(report.chain().len(), 2);
    assert!(report.chain().iter().all(|frame| frame.detail() == &ReportDetail::Withheld));
}

#[test]
fn missing_head_cell_branch_survives_invariant_failure_translation() {
    use crate::facade::provider_session::WorthQueryInvariantExecutionFailure;
    use worth_query_execution_contracts::facade::{
        HeadCellRegistrationStop, WorthQueryHeadCellBranchIdentityRefusal,
    };
    use worth_relational::facade::{branch::RelationalBranchIdentityDenial, history::BranchId};

    let original = RelationalBranchIdentityDenial::UnknownBranch(BranchId("private-head".into()));
    let registration = HeadCellRegistrationStop::branch_identity_refused(original.clone());
    let error: &dyn Reportable = &registration;
    assert_eq!(error.denial_class(), DenialClass::NotFound);
    assert_eq!(
        error
            .source()
            .unwrap()
            .downcast_ref::<WorthQueryHeadCellBranchIdentityRefusal>()
            .unwrap()
            .relational_denial(),
        &original,
    );

    let HeadCellRegistrationStop::BranchIdentity(cause) = registration else {
        panic!("the branch lookup must remain a distinct registration stop");
    };
    let failure = WorthQueryInvariantExecutionFailure::head_cell_branch_identity(cause);
    let error: &dyn Reportable = &failure;
    let cause = error
        .source()
        .unwrap()
        .source()
        .unwrap()
        .downcast_ref::<WorthQueryHeadCellBranchIdentityRefusal>()
        .unwrap();
    assert_eq!(cause.relational_denial(), &original);
    assert!(!error
        .to_operator_report(DiagnosticDetail::Redacted)
        .to_canonical_json()
        .contains("private-head"));
}

#[test]
fn activation_registry_capacity_overflow_keeps_the_reservation_error() {
    use crate::basis::WorthQueryProductBranchAdmissionDenial as Admission;
    use crate::domain_computation::execution_runtime::product_world::activation::{
        WorthQueryProductActivationDenial as Activation, WorthQueryProductActivationRegistry,
    };
    use std::collections::TryReserveError;
    use worth_runtime_world::facade::*;

    let limits = RuntimeWorldBudgets::install(RuntimeWorldBudgetInstallation {
        branches: RuntimeWorldBranchBudgetInstallation {
            live_product_branches: usize::MAX as u64,
        },
        history: RuntimeWorldHistoryBudgetInstallation {
            retained_composite_commits: 1,
            history_metadata_bytes: 1,
        },
        observations: RuntimeWorldObservationBudgetInstallation {
            active_observations: 1,
        },
        publication: RuntimeWorldPublicationBudgetInstallation {
            active_publication_attempts: 1,
        },
        recovery: RuntimeWorldRecoveryBudgetInstallation {
            retained_product_unpublished_records: 1,
            retained_partial_metadata_bytes: 1,
        },
        retention: RuntimeWorldRetentionBudgetInstallation {
            unique_exact_component_pins: 1,
            in_flight_pin_acquisition_reservations: 1,
        },
        custody: RuntimeWorldCustodyBudgetInstallation {
            owner_created_component_custody_records: 1,
        },
    })
    .expect("the requested population fits the budget's integer representation");
    let cause = match WorthQueryProductActivationRegistry::new(limits.live_product_branches()) {
        Err(cause @ Activation::AllocationRejected(_)) => cause,
        Err(other) => panic!("expected allocator refusal, got {other}"),
        Ok(_) => panic!("activation allocation must refuse an unrepresentable table"),
    };

    let denial = Admission::from(cause);
    assert!(!denial.is_transient());
    let error: &dyn Reportable = &denial;
    assert_eq!(error.denial_class(), DenialClass::Exhausted);
    assert!(error
        .source()
        .unwrap()
        .source()
        .unwrap()
        .is::<TryReserveError>());
    assert_eq!(
        error
            .to_operator_report(DiagnosticDetail::Redacted)
            .chain()
            .len(),
        2
    );
}

#[test]
fn managed_index_session_preserves_product_activation_metadata_and_sources() {
    use crate::basis::WorthQueryProductBranchAdmissionDenial as Product;
    use crate::domain_computation::provider_session::graph_obligation::WorthQueryManagedIndexSessionDenial as Session;
    use std::error::Error;
    use worth_execution::report::{Disposition, RetryHint};
    use worth_query_execution_contracts::facade::WorthQueryProductActivationDenial as Activation;

    for (cause, class, disposition) in [
        (
            Activation::UnknownProductBranch,
            DenialClass::NotFound,
            Disposition::Final,
        ),
        (
            Activation::PublicationInProgress,
            DenialClass::Conflict,
            Disposition::Retry(RetryHint::AfterBackoff),
        ),
        (
            Activation::RegistryUnavailable,
            DenialClass::Unavailable,
            Disposition::Final,
        ),
    ] {
        let denial = Session::Product(Product::from(cause.clone()));
        let report = denial.to_operator_report(DiagnosticDetail::Redacted);
        assert_eq!(report.denial_class(), class);
        assert_eq!(report.disposition(), disposition);
        let product = denial.source().unwrap().downcast_ref::<Product>().unwrap();
        assert_eq!(
            product.source().unwrap().downcast_ref::<Activation>(),
            Some(&cause),
        );
        assert_eq!(report.chain().len(), 2);
        assert!(report
            .chain()
            .iter()
            .all(|frame| frame.detail() == &ReportDetail::Withheld));
    }
}

#[test]
fn managed_index_session_preserves_execution_metadata_and_sources() {
    use crate::domain_computation::provider_session::graph_obligation::WorthQueryManagedIndexSessionDenial as Session;
    use std::error::Error;
    use worth_execution::report::Disposition;
    use worth_relational::facade::transactions::RelationalExecutionDenialCause as Cause;

    let denial = Session::Execution(Cause::DeadlineElapsed);
    let report = denial.to_operator_report(DiagnosticDetail::Redacted);
    assert_eq!(report.denial_class(), DenialClass::DeadlineElapsed);
    assert_eq!(report.disposition(), Disposition::Final);
    assert_eq!(
        denial.source().unwrap().downcast_ref::<Cause>(),
        Some(&Cause::DeadlineElapsed)
    );

    let denial = Session::Request(WorkCeilingDenial::Panicked);
    let report = denial.to_operator_report(DiagnosticDetail::Redacted);
    assert_eq!(report.denial_class(), DenialClass::Defect);
    assert_eq!(report.disposition(), Disposition::Escalate);
    assert_eq!(
        denial.source().unwrap().downcast_ref::<WorkCeilingDenial>(),
        Some(&WorkCeilingDenial::Panicked)
    );
}
